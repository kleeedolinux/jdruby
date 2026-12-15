# Differential: OpenSSL::X509 parse / verify / build on fixed certificates.
require "openssl"
require_relative "_fixtures"
D = ->(s) { OpenSSL::Digest.hexdigest("SHA256", s)[0, 16] }

ca = OpenSSL::X509::Certificate.new(CA_PEM)
leaf = OpenSSL::X509::Certificate.new(LEAF_PEM)
rc = OpenSSL::X509::Certificate.new(RSA_CERT_PEM)
[ca, leaf, rc].each do |c|
  p c.version, c.serial.to_i, c.serial.class, c.subject.to_s, c.issuer.to_s
  p c.not_before, c.not_after, c.signature_algorithm, c.public_key.class
  p c.subject.to_a, c.subject.to_s(OpenSSL::X509::Name::RFC2253), c.subject.to_s(OpenSSL::X509::Name::ONELINE)
  c.extensions.each { |e| p [e.oid, e.value, e.critical?] }
  p c.to_pem == (c.equal?(ca) ? CA_PEM : c.equal?(leaf) ? LEAF_PEM : RSA_CERT_PEM), D.(c.to_der)
end
p ca.verify(ca.public_key), leaf.verify(ca.public_key), leaf.verify(leaf.public_key), rc.verify(rc.public_key)
p leaf.check_private_key(OpenSSL::PKey.read(EC384_PEM)), leaf.check_private_key(OpenSSL::PKey.read(EC_PEM))
p ca == OpenSSL::X509::Certificate.new(ca.to_der), ca == leaf
p leaf.extensions.first.to_h.to_a, leaf.extensions.map(&:to_a).size
p OpenSSL::X509::Certificate.load(CA_PEM + LEAF_PEM).size

# Store
st = OpenSSL::X509::Store.new
st.add_cert(ca)
p st.verify(leaf), st.error, st.error_string, st.chain.size
p st.verify(ca), st.error
st2 = OpenSSL::X509::Store.new
p st2.verify(leaf), st2.error, st2.error_string
p st2.verify(rc), st2.error, st2.error_string
st2.add_cert(rc)
p st2.verify(rc), st2.verify(leaf, [ca]), st2.error
st3 = OpenSSL::X509::Store.new
st3.add_cert(ca)
st3.time = Time.utc(2050, 1, 1)
p st3.verify(leaf), st3.error, st3.error_string
called = []
st4 = OpenSSL::X509::Store.new
st4.verify_callback = ->(ok, ctx) { called << [ok, ctx.error]; true }
p st4.verify(leaf), called.first
sd = OpenSSL::X509::Store.new
sd.set_default_paths
p sd.verify(leaf)

# Name
n = OpenSSL::X509::Name.new([["CN", "x"], ["O", "Org, Inc"], ["C", "DE"]])
p n.to_s, n.to_s(OpenSSL::X509::Name::RFC2253), n.to_a, D.(n.to_der)
p OpenSSL::X509::Name.parse("/CN=a/O=b") == OpenSSL::X509::Name.parse("/CN=a/O=b"), OpenSSL::X509::Name.parse("/CN=a") <=> OpenSSL::X509::Name.parse("/CN=b")
p OpenSSL::X509::Name.parse_rfc2253("CN=foo,O=bar").to_s
p OpenSSL::X509::Name.new(n.to_der).to_s
m = OpenSSL::X509::Name.new
m.add_entry("emailAddress", "a@b.c")
m.add_entry("DC", "org")
p m.to_a

# build + sign (signature bytes are random for EC; check structure and verification)
key = OpenSSL::PKey.read(RSA_PEM)
c = OpenSSL::X509::Certificate.new
c.version = 2
c.serial = OpenSSL::BN.new("123456789012345678901234567890")
c.subject = c.issuer = OpenSSL::X509::Name.parse("/CN=built")
c.public_key = key
c.not_before = Time.utc(2025, 1, 1)
c.not_after = Time.utc(2026, 1, 1)
ef = OpenSSL::X509::ExtensionFactory.new(c, c)
c.add_extension(ef.create_extension("basicConstraints", "CA:TRUE,pathlen:0", true))
c.add_extension(ef.create_extension("subjectKeyIdentifier", "hash"))
c.add_extension(ef.create_extension("subjectAltName", "DNS:a.example,DNS:*.b.example,email:x@y.z"))
c.sign(key, OpenSSL::Digest.new("SHA256"))
p D.(c.to_der), c.verify(key), c.signature_algorithm
c2 = OpenSSL::X509::Certificate.new(c.to_pem)
p c2.serial.to_i, c2.extensions.map(&:value), c2.subject_key_identifier&.bytesize
ek = OpenSSL::PKey.read(EC_PEM)
c.sign(ek, "SHA384")
p c.signature_algorithm, OpenSSL::X509::Certificate.new(c.to_der).verify(ek)
e = OpenSSL::X509::Extension.new("nsComment", OpenSSL::ASN1::IA5String("hello"))
p e.to_der.unpack1("H*"), OpenSSL::X509::Extension.new(e.to_der).value
p OpenSSL::SSL.verify_certificate_identity(leaf, "localhost"), OpenSSL::SSL.verify_certificate_identity(leaf, "example.com")
p OpenSSL::SSL.verify_certificate_identity(c2, "q.b.example"), OpenSSL::SSL.verify_certificate_identity(c2, "a.example")
