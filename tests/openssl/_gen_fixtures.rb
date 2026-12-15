# Prints fixture literals for tests/openssl/*.rb (run with the reference: /usr/bin/ruby).
# Leading "_" keeps conform.py from running it as a test.
require "openssl"
rsa = OpenSSL::PKey::RSA.new(1024)
ec = OpenSSL::PKey::EC.generate("prime256v1")
ec384 = OpenSSL::PKey::EC.generate("secp384r1")
ed = OpenSSL::PKey.generate_key("ED25519")
msg = "jdruby differential message"
puts "RSA_PEM = <<~PEM\n#{rsa.to_pem}PEM"
puts "EC_PEM = <<~PEM\n#{ec.to_pem}PEM"
puts "EC384_PEM = <<~PEM\n#{ec384.to_pem}PEM"
puts "ED_PEM = <<~PEM\n#{ed.private_to_pem}PEM"
puts "PSS_SIG = #{[rsa.sign_pss("SHA256", msg, salt_length: :digest, mgf1_hash: "SHA256")].pack('m0').inspect}"
puts "OAEP_CT = #{[rsa.public_encrypt(msg, OpenSSL::PKey::RSA::PKCS1_OAEP_PADDING)].pack('m0').inspect}"
puts "OAEP256_CT = #{[rsa.encrypt(msg, 'rsa_padding_mode' => 'oaep', 'rsa_oaep_md' => 'sha256')].pack('m0').inspect}"
puts "PKCS1_CT = #{[rsa.public_encrypt(msg)].pack('m0').inspect}"
puts "EC_SIG = #{[ec.sign('SHA256', msg)].pack('m0').inspect}"
puts "EC384_SIG = #{[ec384.sign('SHA384', msg)].pack('m0').inspect}"
puts "ENC_PKCS8 = <<~PEM\n#{rsa.private_to_pem(OpenSSL::Cipher.new('aes-256-cbc'), 'secret')}PEM"
puts "ENC_LEGACY = <<~PEM\n#{rsa.to_pem(OpenSSL::Cipher.new('aes-128-cbc'), 'secret')}PEM"
# self-signed CA + leaf, EC
ca_key = ec
name = OpenSSL::X509::Name.parse("/C=US/O=jdruby/CN=jdruby test CA")
ca = OpenSSL::X509::Certificate.new
ca.version = 2
ca.serial = 1
ca.subject = name
ca.issuer = name
ca.public_key = ca_key
ca.not_before = Time.utc(2024, 1, 1)
ca.not_after = Time.utc(2044, 1, 1)
ef = OpenSSL::X509::ExtensionFactory.new
ef.subject_certificate = ca
ef.issuer_certificate = ca
ca.add_extension(ef.create_extension("basicConstraints", "CA:TRUE", true))
ca.add_extension(ef.create_extension("keyUsage", "keyCertSign, cRLSign", true))
ca.add_extension(ef.create_extension("subjectKeyIdentifier", "hash", false))
ca.add_extension(ef.create_extension("authorityKeyIdentifier", "keyid:always", false))
ca.sign(ca_key, "SHA256")
leaf_key = ec384
leaf = OpenSSL::X509::Certificate.new
leaf.version = 2
leaf.serial = 0x1234567890abcdef
leaf.subject = OpenSSL::X509::Name.parse("/CN=localhost")
leaf.issuer = name
leaf.public_key = leaf_key
leaf.not_before = Time.utc(2024, 1, 1)
leaf.not_after = Time.utc(2044, 1, 1)
ef = OpenSSL::X509::ExtensionFactory.new(ca, leaf)
leaf.add_extension(ef.create_extension("basicConstraints", "CA:FALSE"))
leaf.add_extension(ef.create_extension("keyUsage", "digitalSignature, keyEncipherment", true))
leaf.add_extension(ef.create_extension("extendedKeyUsage", "serverAuth,clientAuth"))
leaf.add_extension(ef.create_extension("subjectAltName", "DNS:localhost,IP:127.0.0.1"))
leaf.add_extension(ef.create_extension("subjectKeyIdentifier", "hash"))
leaf.add_extension(ef.create_extension("authorityKeyIdentifier", "keyid:always"))
leaf.sign(ca_key, "SHA256")
puts "CA_PEM = <<~PEM\n#{ca.to_pem}PEM"
puts "LEAF_PEM = <<~PEM\n#{leaf.to_pem}PEM"
rc = OpenSSL::X509::Certificate.new
rc.version = 2
rc.serial = 7
rc.subject = rc.issuer = OpenSSL::X509::Name.parse("/CN=rsa self")
rc.public_key = rsa.public_key
rc.not_before = Time.utc(2024, 1, 1)
rc.not_after = Time.utc(2044, 1, 1)
rc.sign(rsa, "SHA256")
puts "RSA_CERT_PEM = <<~PEM\n#{rc.to_pem}PEM"
