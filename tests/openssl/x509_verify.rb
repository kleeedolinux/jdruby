# Differential: X509::Store#verify on chains built here (CA flag, pathlen, keyUsage,
# validity, bad signatures) and SSL.verify_certificate_identity host matching.
require "openssl"
require_relative "_fixtures"

K_ROOT = OpenSSL::PKey.read(EC_PEM)
K_INT = OpenSSL::PKey.read(EC384_PEM)
K_LEAF = OpenSSL::PKey::RSA.new(RSA_PEM)
NOW = Time.at(1_750_000_000)

def cert(subj, key, issuer, ikey, exts: [], nb: NOW - 86_400, na: NOW + 86_400 * 30, serial: 1, version: 2)
  c = OpenSSL::X509::Certificate.new
  c.version = version
  c.serial = serial
  c.subject = OpenSSL::X509::Name.parse(subj)
  c.issuer = issuer ? issuer.subject : c.subject
  c.public_key = key.is_a?(OpenSSL::PKey::EC) || key.is_a?(OpenSSL::PKey::RSA) ? key : key
  c.not_before = nb
  c.not_after = na
  ef = OpenSSL::X509::ExtensionFactory.new
  ef.subject_certificate = c
  ef.issuer_certificate = issuer || c
  exts.each { |n, v, crit| c.add_extension(ef.create_extension(n, v, crit)) }
  c.sign(ikey, "SHA256")
  c
end

def check(label, leaf, roots, chain = [])
  st = OpenSSL::X509::Store.new
  roots.each { |r| st.add_cert(r) }
  st.time = NOW
  r = st.verify(leaf, chain)
  puts "#{label}: #{r} #{st.error} #{st.error_string}"
rescue StandardError => e
  puts "#{label}: #{e.class}"
end

CA = [["basicConstraints", "CA:TRUE", true], ["keyUsage", "keyCertSign, cRLSign", true]].freeze
root = cert("/CN=Root", K_ROOT, nil, K_ROOT, exts: CA)
int = cert("/CN=Int", K_INT, root, K_ROOT, exts: CA, serial: 2)
leaf = cert("/CN=leaf.example.com", K_LEAF, int, K_INT, serial: 3,
            exts: [["basicConstraints", "CA:FALSE", false], ["subjectAltName", "DNS:leaf.example.com,DNS:*.w.example.com,IP:10.0.0.1", false]])
check("good chain", leaf, [root], [int])
check("missing intermediate", leaf, [root])
check("leaf direct", int, [root])

noca = cert("/CN=Int", K_INT, root, K_ROOT, exts: [["basicConstraints", "CA:FALSE", true]], serial: 4)
check("issuer CA:FALSE", cert("/CN=x", K_LEAF, noca, K_INT, serial: 5), [root], [noca])
nobc = cert("/CN=Int", K_INT, root, K_ROOT, serial: 6)
check("issuer no basicConstraints", cert("/CN=x", K_LEAF, nobc, K_INT, serial: 7), [root], [nobc])
noku = cert("/CN=Int", K_INT, root, K_ROOT, exts: [["basicConstraints", "CA:TRUE", true], ["keyUsage", "digitalSignature", true]], serial: 8)
check("issuer keyUsage w/o keyCertSign", cert("/CN=x", K_LEAF, noku, K_INT, serial: 9), [root], [noku])

root0 = cert("/CN=Root0", K_ROOT, nil, K_ROOT, exts: [["basicConstraints", "CA:TRUE,pathlen:0", true]])
int0 = cert("/CN=Int0", K_INT, root0, K_ROOT, exts: CA, serial: 10)
check("pathlen 0 + 1 intermediate", cert("/CN=x", K_LEAF, int0, K_INT, serial: 11), [root0], [int0])
check("pathlen 0 direct", cert("/CN=x", K_LEAF, root0, K_ROOT, serial: 12), [root0])

check("expired leaf", cert("/CN=x", K_LEAF, root, K_ROOT, na: NOW - 10, serial: 13), [root])
check("not yet valid leaf", cert("/CN=x", K_LEAF, root, K_ROOT, nb: NOW + 100, serial: 14), [root])
oldroot = cert("/CN=Root", K_ROOT, nil, K_ROOT, exts: CA, na: NOW - 10)
check("expired root", cert("/CN=x", K_LEAF, oldroot, K_ROOT, serial: 15), [oldroot])
check("expired intermediate", cert("/CN=x", K_LEAF, int, K_INT, serial: 16), [root],
      [cert("/CN=Int", K_INT, root, K_ROOT, exts: CA, na: NOW - 10, serial: 17)])
check("bad signature", cert("/CN=x", K_LEAF, root, K_INT, serial: 18), [root])
check("self-signed untrusted", root, [])
check("self-signed trusted", root, [root])
check("unknown root", leaf, [cert("/CN=Other", K_ROOT, nil, K_ROOT, exts: CA)], [int])

H = OpenSSL::SSL
%w[leaf.example.com LEAF.Example.COM a.w.example.com w.example.com a.b.w.example.com example.com
   10.0.0.1 10.0.0.2 leaf.example.com. evil.com].each do |h|
  puts "host #{h}: #{H.verify_certificate_identity(leaf, h)}"
end
cn_only = cert("/CN=cn.example.com", K_LEAF, root, K_ROOT, serial: 19)
puts "cn only: #{H.verify_certificate_identity(cn_only, 'cn.example.com')} #{H.verify_certificate_identity(cn_only, 'x.example.com')}"
san_cn = cert("/CN=cn.example.com", K_LEAF, root, K_ROOT, serial: 20, exts: [["subjectAltName", "DNS:other.example.com", false]])
puts "no CN fallback with SAN: #{H.verify_certificate_identity(san_cn, 'cn.example.com')}"
%w[*.com *.example.com a.*.example.com *.*.example.com].each do |pat|
  puts "wild #{pat}: #{%w[a.com a.example.com xa.example.com ax.example.com a.b.example.com].map { |h| H.verify_hostname(h, pat) }}"
end
