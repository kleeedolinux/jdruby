# Differential: OpenSSL::PKey::RSA on fixed keys (run with --ref /usr/bin/ruby).
require "openssl"
require_relative "_fixtures"
MSG = "jdruby differential message"
D = ->(s) { OpenSSL::Digest.hexdigest("SHA256", s)[0, 16] }

k = OpenSSL::PKey::RSA.new(RSA_PEM)
p k.class, k.private?, k.public?, k.n.num_bits, k.e.to_i
p k.n.to_s(16)[0, 32], k.d.to_s(16)[-16..], k.p.to_i * k.q.to_i == k.n.to_i
p k.to_pem == RSA_PEM, D.(k.to_der), D.(k.public_key.to_der), D.(k.public_to_der)
p k.export == RSA_PEM, k.to_s == RSA_PEM
pub = k.public_key
p pub.private?, pub.public?, pub.to_pem.lines.first, pub.to_pem == k.public_to_pem
p D.(k.private_to_der), k.private_to_pem.lines.first
p k.params.keys.sort, k.params["e"].to_i

# deterministic PKCS1 v1.5 signatures
%w[SHA1 SHA256 SHA384 SHA512].each do |h|
  s = k.sign(h, MSG)
  p [h, D.(s), pub.verify(h, s, MSG), pub.verify(h, s, MSG + "x")]
end
p D.(k.sign(OpenSSL::Digest.new("SHA256"), MSG))
p pub.verify("SHA256", "\0" * 128, MSG)

# PSS made by the other side
sig = PSS_SIG.unpack1("m")
p pub.verify_pss("SHA256", sig, MSG, salt_length: :digest, mgf1_hash: "SHA256")
p pub.verify_pss("SHA256", sig, MSG, salt_length: :auto, mgf1_hash: "SHA256")
p pub.verify_pss("SHA256", sig, MSG + "!", salt_length: :auto, mgf1_hash: "SHA256")
p pub.verify("SHA256", sig, MSG, rsa_padding_mode: "pss", rsa_pss_saltlen: "auto")
s2 = k.sign_pss("SHA256", MSG, salt_length: :max, mgf1_hash: "SHA256")
p s2.bytesize, pub.verify_pss("SHA256", s2, MSG, salt_length: :auto, mgf1_hash: "SHA256")
s3 = k.sign("SHA256", MSG, rsa_padding_mode: "pss", rsa_pss_saltlen: "digest", rsa_mgf1_md: "SHA256")
p pub.verify_pss("SHA256", s3, MSG, salt_length: 32, mgf1_hash: "SHA256")

# decrypt ciphertexts made by the other side
p k.private_decrypt(OAEP_CT.unpack1("m"), OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING)
p k.private_decrypt(PKCS1_CT.unpack1("m"))
p k.decrypt(OAEP256_CT.unpack1("m"), "rsa_padding_mode" => "oaep", "rsa_oaep_md" => "sha256")
begin
  k.private_decrypt(PKCS1_CT.unpack1("m"), OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING)
rescue OpenSSL::PKey::PKeyError => e
  p e.class.ancestors.include?(OpenSSL::PKey::PKeyError)
end
# round trips
p k.private_decrypt(pub.public_encrypt("hi")), k.private_decrypt(pub.public_encrypt("hi", 4), 4)
p pub.public_decrypt(k.private_encrypt("raw")), k.decrypt(pub.encrypt("x", "rsa_padding_mode" => "oaep"), "rsa_padding_mode" => "oaep")

# encrypted keys from the other side
k2 = OpenSSL::PKey.read(ENC_PKCS8, "secret")
p k2.class, k2.to_pem == RSA_PEM
k3 = OpenSSL::PKey::RSA.new(ENC_LEGACY, "secret")
p k3.to_pem == RSA_PEM
k4 = OpenSSL::PKey::RSA.new(ENC_LEGACY) { "secret" }
p k4.n == k.n
begin
  OpenSSL::PKey.read(ENC_PKCS8, "wrong")
rescue OpenSSL::PKey::PKeyError => e
  p :bad_pass
end
# our own encrypted output reads back
p OpenSSL::PKey.read(k.private_to_pem(OpenSSL::Cipher.new("aes-128-cbc"), "pw"), "pw").to_pem == RSA_PEM
p OpenSSL::PKey::RSA.new(k.export(OpenSSL::Cipher.new("aes-256-cbc"), "pw"), "pw").to_pem == RSA_PEM

# other input forms
p OpenSSL::PKey::RSA.new(k.to_der).private?, OpenSSL::PKey::RSA.new(k.public_to_der).private?
p OpenSSL::PKey.read(k.public_to_pem).class, OpenSSL::PKey.read(k.private_to_der).private?
begin
  OpenSSL::PKey::RSA.new("garbage")
rescue OpenSSL::PKey::RSAError => e
  p e.class
end
seq = OpenSSL::ASN1::Sequence([OpenSSL::ASN1::Integer(k.n), OpenSSL::ASN1::Integer(k.e)])
p OpenSSL::PKey::RSA.new(seq.to_der).public_to_pem == k.public_to_pem

g = OpenSSL::PKey::RSA.generate(1024)
p g.n.num_bits, g.e.to_i, g.private?, g.p.prime?, g.public_key.verify("SHA256", g.sign("SHA256", "z"), "z")
g2 = OpenSSL::PKey.generate_key("RSA", rsa_keygen_bits: 1024)
p g2.n.num_bits
p k.compare?(pub), k.compare?(g)
p k.oid
