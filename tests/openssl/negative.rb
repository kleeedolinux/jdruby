# Differential negative tests (run with tests/openssl/_diff.sh): tampered inputs must
# fail the same way as the reference (exception class / false), never succeed or crash.
require "openssl"
require_relative "_fixtures"

def t(label)
  r = yield
  puts "#{label}: ok #{r.inspect[0, 60]}"
rescue StandardError => e
  puts "#{label}: #{e.class}"
end

def flip(s, i = -1)
  s = s.b.dup
  s.setbyte(i, s.getbyte(i) ^ 1)
  s
end

k = OpenSSL::PKey::RSA.new(RSA_PEM)
pub = k.public_key
msg = "attack at dawn"

# RSA PKCS#1 v1.5 / OAEP decryption of tampered ciphertexts
c1 = pub.public_encrypt(msg)
t("pkcs1 roundtrip") { k.private_decrypt(c1) == msg }
t("pkcs1 tampered") { k.private_decrypt(flip(c1)) == msg }
t("pkcs1 zero ct") { k.private_decrypt("\0".b * 128) }
t("pkcs1 ct >= n") { k.private_decrypt("\xff".b * 128) }
t("pkcs1 ct too long") { k.private_decrypt("\x01".b * 129) }
t("pkcs1 public key decrypt") { pub.private_decrypt(c1) }
co = pub.public_encrypt(msg, OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING)
t("oaep roundtrip") { k.private_decrypt(co, OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING) == msg }
t("oaep tampered") { k.private_decrypt(flip(co), OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING) }
t("oaep as pkcs1") { k.private_decrypt(co) == msg }
t("pkcs1 as oaep") { k.private_decrypt(c1, OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING) }
o2 = pub.encrypt(msg, "rsa_padding_mode" => "oaep", "rsa_oaep_md" => "SHA256", "rsa_mgf1_md" => "SHA256")
t("oaep256 roundtrip") { k.decrypt(o2, "rsa_padding_mode" => "oaep", "rsa_oaep_md" => "SHA256", "rsa_mgf1_md" => "SHA256") == msg }
t("oaep256 wrong md") { k.decrypt(o2, "rsa_padding_mode" => "oaep") }
t("oaep data too large") { pub.public_encrypt("x" * 100, OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING) }
t("pkcs1 data too large") { pub.public_encrypt("x" * 118) }
t("pkcs1 data max") { pub.public_encrypt("x" * 117).bytesize }
t("none roundtrip") { m = "\0".b + "y" * 127; k.private_decrypt(pub.public_encrypt(m, OpenSSL::PKey::RSA::NO_PADDING), OpenSSL::PKey::RSA::NO_PADDING) == m }
t("private_encrypt roundtrip") { pub.public_decrypt(k.private_encrypt(msg)) == msg }
t("public_decrypt tampered") { pub.public_decrypt(flip(k.private_encrypt(msg))) }

# signatures
%w[SHA1 SHA224 SHA256 SHA384 SHA512].each do |h|
  s = k.sign(h, msg)
  t("sign #{h}") { [pub.verify(h, s, msg), pub.verify(h, flip(s), msg), pub.verify(h, s, msg + "!"), pub.verify(h, s[0..-2], msg)] }
end
t("sign with public key") { pub.sign("SHA256", msg) }
s = k.sign("SHA256", msg)
t("verify wrong digest") { pub.verify("SHA1", s, msg) }
t("verify sig >= n") { pub.verify("SHA256", "\xff".b * 128, msg) }
ps = k.sign_pss("SHA256", msg, salt_length: :digest, mgf1_hash: "SHA256")
t("pss ok") { pub.verify_pss("SHA256", ps, msg, salt_length: :auto, mgf1_hash: "SHA256") }
t("pss tampered") { pub.verify_pss("SHA256", flip(ps), msg, salt_length: :auto, mgf1_hash: "SHA256") }
t("pss wrong salt len") { pub.verify_pss("SHA256", ps, msg, salt_length: 20, mgf1_hash: "SHA256") }
t("pss wrong mgf") { pub.verify_pss("SHA256", ps, msg, salt_length: :auto, mgf1_hash: "SHA1") }
pm = k.sign_pss("SHA256", msg, salt_length: :max, mgf1_hash: "SHA256")
t("pss max") { [pub.verify_pss("SHA256", pm, msg, salt_length: :max, mgf1_hash: "SHA256"), pub.verify_pss("SHA256", pm, msg, salt_length: :digest, mgf1_hash: "SHA256")] }
t("pss salt too big") { k.sign_pss("SHA512", msg, salt_length: 100, mgf1_hash: "SHA512") }

# fresh keys from the generator
g = OpenSSL::PKey::RSA.new(1024)
t("gen") { [g.n.num_bits, g.e.to_i, (g.q.to_i * g.iqmp.to_i) % g.p.to_i, g.dmp1.to_i == g.d.to_i % (g.p.to_i - 1), g.p.to_i * g.q.to_i == g.n.to_i] }
t("gen roundtrip") { g.private_decrypt(g.public_encrypt(msg)) == msg && g.public_key.verify("SHA256", g.sign("SHA256", msg), msg) }
t("gen 3") { OpenSSL::PKey::RSA.generate(1024, 3).e.to_i }
t("gen der reload") { OpenSSL::PKey::RSA.new(g.to_der).private_decrypt(g.public_encrypt(msg)) == msg }
t("gen too small") { OpenSSL::PKey::RSA.new(256) }

# AEAD tags
%w[aes-128-gcm aes-256-gcm chacha20-poly1305].each do |name|
  key = "k" * (name.start_with?("aes-128") ? 16 : 32)
  iv = "i" * 12
  e = OpenSSL::Cipher.new(name).encrypt
  e.key = key
  e.iv = iv
  e.auth_data = "hdr"
  ct = e.update("secret payload") + e.final
  tag = e.auth_tag
  dec = lambda do |c, tg, aad|
    d = OpenSSL::Cipher.new(name).decrypt
    d.key = key
    d.iv = iv
    d.auth_tag = tg
    d.auth_data = aad
    d.update(c) + d.final
  end
  t("#{name} ok") { dec.(ct, tag, "hdr") }
  t("#{name} bad tag") { dec.(ct, flip(tag), "hdr") }
  t("#{name} bad ct") { dec.(flip(ct, 0), tag, "hdr") }
  t("#{name} bad aad") { dec.(ct, tag, "hdX") }
end
# CBC padding
e = OpenSSL::Cipher.new("aes-128-cbc").encrypt
e.key = "k" * 16
e.iv = "i" * 16
ct = e.update("sixteen byte msg!") + e.final
d = OpenSSL::Cipher.new("aes-128-cbc").decrypt
d.key = "k" * 16
d.iv = "i" * 16
t("cbc bad padding") { d.update(flip(ct)) + d.final }

# MAC comparison helpers
t("secure_compare") { [OpenSSL.secure_compare("abc", "abc"), OpenSSL.secure_compare("abc", "abd"), OpenSSL.secure_compare("abc", "abcd")] }
t("fixed_length eq len") { OpenSSL.fixed_length_secure_compare("abc", "abd") }
t("fixed_length diff len") { OpenSSL.fixed_length_secure_compare("abc", "ab") }
h1 = OpenSSL::HMAC.new("key", "SHA256")
h1 << "data"
h2 = OpenSSL::HMAC.new("key", "SHA256")
h2 << "datb"
t("hmac ==") { [h1 == h1.dup, h1 == h2] }

# digests
%w[SHA224 SHA512-256 SHA3-256 SHA3-512 SHA512-224 SHA3-224 SHA3-384].each do |n|
  t("digest #{n}") { [OpenSSL::Digest.hexdigest(n, "abc")[0, 24], OpenSSL::Digest.new(n).digest_length, OpenSSL::HMAC.hexdigest(n, "k", "abc")[0, 16]] }
end

# random
t("random size") { [OpenSSL::Random.random_bytes(32).bytesize, OpenSSL::Random.random_bytes(0)] }
t("random negative") { OpenSSL::Random.random_bytes(-1) }
