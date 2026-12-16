# verify_mode PEER + verify_hostname false: chain checked, the name is not (faraday ssl specs).
# Reference: a CRuby with openssl (~/cmp1/ruby/bin/ruby; ~/jdruby/ref has no openssl).
require 'openssl'
require 'socket'
def mk(cn, issuer_cert, issuer_key, ca:, san: nil)
  key = OpenSSL::PKey::RSA.new(2048)
  c = OpenSSL::X509::Certificate.new
  c.version = 2
  c.serial = rand(1 << 40)
  c.subject = OpenSSL::X509::Name.parse("/CN=#{cn}")
  c.issuer = issuer_cert ? issuer_cert.subject : c.subject
  c.public_key = key.public_key
  c.not_before = Time.now - 60
  c.not_after = Time.now + 3600
  ef = OpenSSL::X509::ExtensionFactory.new(issuer_cert || c, c)
  c.add_extension(ef.create_extension("basicConstraints", ca ? "CA:TRUE" : "CA:FALSE", true))
  c.add_extension(ef.create_extension("subjectAltName", san)) if san
  c.sign(issuer_key || key, OpenSSL::Digest::SHA256.new)
  [c, key]
end
ca, ca_key = mk("Test CA", nil, nil, ca: true)
leaf, leaf_key = mk("localhost", ca, ca_key, ca: false, san: "DNS:localhost")
self_signed, ss_key = mk("localhost", nil, nil, ca: true, san: "DNS:localhost")

def serve(cert, key, n)
  server = TCPServer.new("127.0.0.1", 0)
  sctx = OpenSSL::SSL::SSLContext.new
  sctx.cert = cert
  sctx.key = key
  th = Thread.new do
    n.times do
      s = server.accept
      ssl = OpenSSL::SSL::SSLSocket.new(s, sctx)
      begin
        ssl.accept
        ssl.write("hi\n")
        ssl.close
      rescue StandardError
        s.close rescue nil
      end
    end
  end
  [server.addr[1], th]
end

def try(port, host, verify_hostname, store)
  ctx = OpenSSL::SSL::SSLContext.new
  ctx.verify_mode = OpenSSL::SSL::VERIFY_PEER
  ctx.verify_hostname = verify_hostname
  ctx.cert_store = store
  sock = TCPSocket.new("127.0.0.1", port)
  ssl = OpenSSL::SSL::SSLSocket.new(sock, ctx)
  ssl.hostname = host
  ssl.connect
  r = ssl.gets
  ssl.close
  [:ok, r]
rescue OpenSSL::SSL::SSLError
  sock.close rescue nil
  [:ssl_error]
end
store = OpenSSL::X509::Store.new
store.add_cert(ca)
port, th = serve(leaf, leaf_key, 4)
p try(port, "localhost", true, store)
p try(port, "127.0.0.1", false, store)
p try(port, "127.0.0.1", true, store)
p try(port, "localhost", false, OpenSSL::X509::Store.new)
th.join(10)
store2 = OpenSSL::X509::Store.new
store2.add_cert(self_signed)
port, th = serve(self_signed, ss_key, 1)
p try(port, "127.0.0.1", false, store2)
th.join(10)
