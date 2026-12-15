# ActiveSupport crypto used by Rails cookies/credentials: KeyGenerator (PBKDF2-HMAC-SHA256),
# MessageVerifier (HMAC), MessageEncryptor (AES-256-GCM and CBC+HMAC), SecureRandom, digests.
require "active_support"
require "active_support/key_generator"
require "active_support/message_verifier"
require "active_support/message_encryptor"
require "openssl"
kg = ActiveSupport::KeyGenerator.new("secret" * 8, iterations: 1000, hash_digest_class: OpenSSL::Digest::SHA256)
key = kg.generate_key("salt", 32)
p key.bytesize, key.unpack1("H*")
v = ActiveSupport::MessageVerifier.new("vsecret", digest: "SHA256", serializer: JSON)
m = v.generate({ "a" => 1 })
p v.verify(m), v.valid_message?(m + "x")
e = ActiveSupport::MessageEncryptor.new(key, cipher: "aes-256-gcm", serializer: JSON)
c = e.encrypt_and_sign({ "user" => 42 })
p e.decrypt_and_verify(c), c.count("-")
e2 = ActiveSupport::MessageEncryptor.new(key, key, cipher: "aes-256-cbc", serializer: JSON)
p e2.decrypt_and_verify(e2.encrypt_and_sign("cbc"))
p OpenSSL::Digest::SHA256.hexdigest("x"), OpenSSL::HMAC.hexdigest("SHA1", "k", "d")
p SecureRandom.hex(8).size, SecureRandom.uuid.size, SecureRandom.alphanumeric(10).size
