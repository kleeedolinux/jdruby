# Differential: OpenSSL::PKey::EC (P-256/P-384) and Ed25519 on fixed keys.
require "openssl"
require_relative "_fixtures"
MSG = "jdruby differential message"
D = ->(s) { OpenSSL::Digest.hexdigest("SHA256", s)[0, 16] }

ec = OpenSSL::PKey::EC.new(EC_PEM)
p ec.class, ec.private?, ec.public?, ec.private_key?, ec.public_key?
p ec.group.curve_name, ec.group.degree, ec.group.order.to_s(16)
p ec.to_pem == EC_PEM, D.(ec.to_der), D.(ec.public_to_der), ec.public_to_pem.lines.first
p D.(ec.private_to_der), ec.private_key.num_bytes <= 32
pt = ec.public_key
p pt.class, D.(pt.to_octet_string(:uncompressed)), D.(pt.to_octet_string(:compressed)), pt.to_bn.num_bytes
p OpenSSL::PKey::EC::Point.new(ec.group, pt.to_octet_string(:compressed)) == pt
p ec.group.generator.mul(ec.private_key) == pt
p ec.verify("SHA256", EC_SIG.unpack1("m"), MSG), ec.verify("SHA256", EC_SIG.unpack1("m"), MSG + "x")
h = OpenSSL::Digest.digest("SHA256", MSG)
p ec.dsa_verify_asn1(h, EC_SIG.unpack1("m"))
s = ec.dsa_sign_asn1(h)
p ec.dsa_verify_asn1(h, s), OpenSSL::ASN1.decode(s).value.size
pub = OpenSSL::PKey::EC.new(ec.public_to_pem)
p pub.private?, pub.verify("SHA256", ec.sign("SHA256", "m2"), "m2")
p OpenSSL::PKey.read(ec.private_to_pem).to_pem == EC_PEM
p OpenSSL::PKey::EC.new(ec.to_der).to_pem == EC_PEM

e384 = OpenSSL::PKey.read(EC384_PEM)
p e384.group.curve_name, e384.verify("SHA384", EC384_SIG.unpack1("m"), MSG), D.(e384.public_to_der)
p e384.public_key.to_octet_string(:uncompressed).bytesize

g = OpenSSL::PKey::EC.generate("prime256v1")
p g.private?, g.group.curve_name
s1 = g.dh_compute_key(ec.public_key)
s2 = ec.dh_compute_key(g.public_key)
p s1 == s2, s1.bytesize, ec.derive(g) == s1
p OpenSSL::PKey::EC.builtin_curves.map(&:first).include?("prime256v1")
p OpenSSL::PKey::EC.new("prime256v1").private?
p OpenSSL::PKey.generate_key("EC", ec_paramgen_curve: "secp384r1").group.curve_name
begin
  OpenSSL::PKey::EC.new("nosuchcurve")
rescue OpenSSL::PKey::PKeyError => e
  p :bad_curve
end
p ec.oid
# jwt-style: build an EC public key from x/y via ASN.1
x, y = pt.to_octet_string(:uncompressed).byteslice(1, 32), pt.to_octet_string(:uncompressed).byteslice(33, 32)
seq = OpenSSL::ASN1::Sequence([
  OpenSSL::ASN1::Sequence([OpenSSL::ASN1::ObjectId("id-ecPublicKey"), OpenSSL::ASN1::ObjectId("prime256v1")]),
  OpenSSL::ASN1::BitString("\x04".b + x + y)
])
p OpenSSL::PKey::EC.new(seq.to_der).public_to_der == ec.public_to_der

# Ed25519 (the reference's openssl gem 3.1 lacks raw_* accessors: take them from the DER)
ed = OpenSSL::PKey.read(ED_PEM)
RAWPUB = ed.public_to_der.byteslice(-32, 32)
RAWPRIV = ed.private_to_der.byteslice(-32, 32)
p ed.oid, ed.class, D.(RAWPUB), D.(RAWPRIV)
p D.(ed.sign(nil, MSG)), ed.verify(nil, ed.sign(nil, MSG), MSG), ed.verify(nil, ed.sign(nil, MSG), "x")
p ed.private_to_pem == ED_PEM, D.(ed.public_to_der), ed.public_to_pem.lines.first
edp = OpenSSL::PKey.read(ed.public_to_pem)
p edp.verify(nil, ed.sign(nil, "q"), "q")
n = OpenSSL::PKey.generate_key("ED25519")
p n.oid, n.verify(nil, n.sign(nil, "k"), "k"), n.public_to_der.bytesize
if ed.respond_to?(:raw_public_key)
  # jdruby (and the openssl gem >= 3.2)
  raise "raw" unless ed.raw_public_key == RAWPUB && ed.raw_private_key == RAWPRIV
  r = OpenSSL::PKey.new_raw_private_key("ED25519", RAWPRIV)
  raise "raw2" unless r.public_to_der == ed.public_to_der
  rp = OpenSSL::PKey.new_raw_public_key("ED25519", RAWPUB)
  raise "raw3" unless rp.verify(nil, ed.sign(nil, "w"), "w")
end
p :done
