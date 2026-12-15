# Differential: TLS client verification failures (wrong host, expired, non-CA issuer,
# untrusted / empty trust store, VERIFY_NONE) against an in-process TLS server whose
# chain is built here. Every failing case must fail on both sides.
require "openssl"
require "socket"
require "tempfile"
require_relative "_fixtures"

K_ROOT = OpenSSL::PKey.read(EC_PEM)
K_INT = OpenSSL::PKey.read(EC384_PEM)
K_LEAF = OpenSSL::PKey::EC.generate("prime256v1")
NOW = Time.now

def cert(subj, key, issuer, ikey, exts: [], nb: NOW - 86_400, na: NOW + 86_400 * 30, serial: 1, digest: "SHA256")
  c = OpenSSL::X509::Certificate.new
  c.version = 2
  c.serial = serial
  c.subject = OpenSSL::X509::Name.parse(subj)
  c.issuer = issuer ? issuer.subject : c.subject
  c.public_key = key
  c.not_before = nb
  c.not_after = na
  ef = OpenSSL::X509::ExtensionFactory.new
  ef.subject_certificate = c
  ef.issuer_certificate = issuer || c
  exts.each { |n, v, crit| c.add_extension(ef.create_extension(n, v, crit)) }
  c.sign(ikey, digest)
  c
end

CA = [["basicConstraints", "CA:TRUE", true], ["keyUsage", "keyCertSign, cRLSign", true]].freeze
LEAF_EXT = [["basicConstraints", "CA:FALSE", false], ["subjectAltName", "DNS:localhost", false],
            ["extendedKeyUsage", "serverAuth", false]].freeze
ROOT = cert("/CN=Test Root", K_ROOT, nil, K_ROOT, exts: CA)
INT = cert("/CN=Test Int", K_INT, ROOT, K_ROOT, exts: CA, serial: 2)

def serve(chain)
  ctx = OpenSSL::SSL::SSLContext.new
  ctx.cert = chain[0]
  ctx.key = K_LEAF
  ctx.extra_chain_cert = chain[1..]
  tcp = TCPServer.new("127.0.0.1", 0)
  srv = OpenSSL::SSL::SSLServer.new(tcp, ctx)
  th = Thread.new do
    s = srv.accept
    s.write("hi")
    s.close
  rescue StandardError, IOError
    nil
  end
  [tcp, th]
end

def client(label, chain, host: "localhost", store: :root, ca_file: nil, mode: OpenSSL::SSL::VERIFY_PEER)
  tcp, th = serve(chain)
  sock = TCPSocket.new("127.0.0.1", tcp.addr[1])
  ctx = OpenSSL::SSL::SSLContext.new
  params = { verify_mode: mode }
  if store == :root
    st = OpenSSL::X509::Store.new
    st.add_cert(ROOT)
    params[:cert_store] = st
  elsif store == :empty
    params[:cert_store] = OpenSSL::X509::Store.new
  end
  params[:ca_file] = ca_file if ca_file
  c = nil
  begin
    ctx.set_params(params)
    c = OpenSSL::SSL::SSLSocket.new(sock, ctx)
    c.hostname = host
    c.sync_close = true
    c.connect
    c.post_connection_check(host) if mode != OpenSSL::SSL::VERIFY_NONE
    puts "#{label}: connected #{c.read(2).inspect}"
  rescue OpenSSL::SSL::SSLError
    puts "#{label}: SSLError"
  rescue StandardError => e
    puts "#{label}: #{e.class}"
  ensure
    c ? (c.close rescue nil) : sock.close
  end
  th.join(5)
  tcp.close
end

good = cert("/CN=localhost", K_LEAF, INT, K_INT, exts: LEAF_EXT, serial: 3)
client("good chain", [good, INT])
client("wrong host", [good, INT], host: "wrong.example")
client("wrong host, VERIFY_NONE", [good, INT], host: "wrong.example", mode: OpenSSL::SSL::VERIFY_NONE)
client("missing intermediate", [good])
client("empty custom store", [good, INT], store: :empty)
Tempfile.create(["empty", ".pem"]) do |f|
  client("empty ca_file", [good, INT], store: nil, ca_file: f.path)
end
Tempfile.create(["other", ".pem"]) do |f|
  f.write(OpenSSL::X509::Certificate.new(CA_PEM).to_pem)
  f.flush
  client("unrelated ca_file", [good, INT], store: nil, ca_file: f.path)
end
client("expired leaf", [cert("/CN=localhost", K_LEAF, INT, K_INT, exts: LEAF_EXT, serial: 4, na: NOW - 3600), INT])
client("not yet valid leaf", [cert("/CN=localhost", K_LEAF, INT, K_INT, exts: LEAF_EXT, serial: 5, nb: NOW + 3600), INT])
noca = cert("/CN=Test Int", K_INT, ROOT, K_ROOT, exts: [["basicConstraints", "CA:FALSE", true]], serial: 6)
client("non-CA issuer", [cert("/CN=localhost", K_LEAF, noca, K_INT, exts: LEAF_EXT, serial: 7), noca])
client("client-auth-only EKU", [cert("/CN=localhost", K_LEAF, INT, K_INT, serial: 8,
                                     exts: [["subjectAltName", "DNS:localhost", false], ["extendedKeyUsage", "clientAuth", false]]), INT])
