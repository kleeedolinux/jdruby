# Differential: OpenSSL::ASN1, OpenSSL::BN, Cipher (AES, ChaCha20-Poly1305), KDF.
require "openssl"

seq = OpenSSL::ASN1::Sequence.new([
  OpenSSL::ASN1::Integer.new(-129), OpenSSL::ASN1::Integer.new(2**70), OpenSSL::ASN1::Boolean.new(true),
  OpenSSL::ASN1::OctetString.new("abc"), OpenSSL::ASN1::Null.new(nil), OpenSSL::ASN1::ObjectId.new("1.2.840.113549.1.1.11"),
  OpenSSL::ASN1::UTF8String.new("héllo"), OpenSSL::ASN1::PrintableString.new("P"),
  OpenSSL::ASN1::UTCTime.new(Time.utc(2030, 5, 6, 7, 8, 9)), OpenSSL::ASN1::GeneralizedTime.new(Time.utc(2060, 1, 2, 3, 4, 5)),
  OpenSSL::ASN1::BitString.new("\x01\x02"), OpenSSL::ASN1::Set.new([OpenSSL::ASN1::Integer.new(0)]),
  OpenSSL::ASN1::Integer.new(5, 0, :IMPLICIT), OpenSSL::ASN1::Integer.new(6, 1, :EXPLICIT),
  OpenSSL::ASN1::ASN1Data.new([OpenSSL::ASN1::Integer.new(1)], 2, :CONTEXT_SPECIFIC),
  OpenSSL::ASN1::Enumerated.new(3), OpenSSL::ASN1::IA5String.new("ia5")
])
der = seq.to_der
p der.unpack1("H*")
d = OpenSSL::ASN1.decode(der)
p d.class, d.value.size, d.tag, d.tag_class
d.value.each { |v| p [v.class, v.tag, v.tag_class, (v.value.is_a?(Array) ? v.value.size : (v.value.is_a?(OpenSSL::BN) ? [:bn, v.value.to_i] : v.value))] }
p d.value[5].sn, d.value[5].ln, d.value[5].oid, d.value[1].value.class
p OpenSSL::ASN1::ObjectId.new("CN").oid, OpenSSL::ASN1::ObjectId.new("2.5.4.3").sn
p OpenSSL::ASN1.decode_all(der + der).size
p OpenSSL::ASN1::Sequence([OpenSSL::ASN1::Integer(1)]).to_der.unpack1("H*")
p OpenSSL::ASN1.decode(["300a02010102020100020100"].pack("H*")).value.map { |x| x.value.to_i }
begin
  OpenSSL::ASN1.decode("\x30\x05\x02".b)
rescue OpenSSL::ASN1::ASN1Error => e
  p :asn1_error
end

b = OpenSSL::BN.new("123456789abcdef0", 16)
p b.to_i, b.to_s, b.to_s(16), b.to_s(2).bytesize, b.num_bits, b.num_bytes, b.to_i
p OpenSSL::BN.new("\x01\x00".b, 2).to_i, OpenSSL::BN.new(255).to_s(0).unpack1("H*"), OpenSSL::BN.new(-5).to_s(16)
p [b + 1, b - b, b * 2, b % 7, b.mod_exp(3, 1000), 3.to_bn.mod_inverse(7), b.gcd(10)].map(&:to_i), (b / 7).map(&:to_i)
p b == b.to_i, b.eql?(OpenSSL::BN.new(b)), b > 1, (2 + OpenSSL::BN.new(3)).to_i, OpenSSL::BN.new(97).prime?, OpenSSL::BN.new(91).prime?
p OpenSSL::BN.rand(64).num_bits, OpenSSL::BN.generate_prime(64).prime?, b.zero?, OpenSSL::BN.new(0).zero?
p b.bit_set?(0), b.odd?, b.negative?, [-b, b.abs, b << 3, b >> 3].map(&:to_i)

key = (1..32).to_a.pack("C*")
iv = (1..12).to_a.pack("C*")
c = OpenSSL::Cipher.new("chacha20-poly1305").encrypt
c.key = key
c.iv = iv
c.auth_data = "aad"
ct = c.update("hello chacha world, this is more than one block of text " * 2) + c.final
tag = c.auth_tag
p ct.unpack1("H*"), tag.unpack1("H*"), c.authenticated?, c.name
dc = OpenSSL::Cipher.new("chacha20-poly1305").decrypt
dc.key = key
dc.iv = iv
dc.auth_tag = tag
dc.auth_data = "aad"
p dc.update(ct[0, 10]) + dc.update(ct[10..]) + dc.final
dc2 = OpenSSL::Cipher.new("chacha20-poly1305").decrypt
dc2.key = key
dc2.iv = iv
dc2.auth_tag = tag
dc2.auth_data = "aaX"
dc2.update(ct)
begin
  dc2.final
rescue OpenSSL::Cipher::CipherError
  p :tag_mismatch
end
p OpenSSL::KDF.scrypt("password", salt: "NaCl", N: 1024, r: 8, p: 16, length: 16).unpack1("H*")
p OpenSSL::KDF.pbkdf2_hmac("pw", salt: "salt", iterations: 1000, length: 20, hash: "SHA256").unpack1("H*")
p OpenSSL::KDF.hkdf("ikm", salt: "salt", info: "info", length: 42, hash: "SHA256").unpack1("H*")
a = OpenSSL::Cipher.new("aes-256-gcm").encrypt
a.key = key
a.iv = iv
a.auth_data = ""
p (a.update("gcm") + a.final).unpack1("H*"), a.auth_tag.unpack1("H*")
