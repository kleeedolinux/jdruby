# Appends an RSA-2048 leaf signed by the test CA (run with the reference: /usr/bin/ruby).
require "openssl"
require_relative "_fixtures"
ca = OpenSSL::X509::Certificate.new(CA_PEM)
ca_key = OpenSSL::PKey.read(EC_PEM)
k = OpenSSL::PKey::RSA.new(2048)
c = OpenSSL::X509::Certificate.new
c.version = 2
c.serial = 99
c.subject = OpenSSL::X509::Name.parse("/CN=localhost/O=rsa leaf")
c.issuer = ca.subject
c.public_key = k
c.not_before = Time.utc(2024, 1, 1)
c.not_after = Time.utc(2044, 1, 1)
ef = OpenSSL::X509::ExtensionFactory.new(ca, c)
c.add_extension(ef.create_extension("subjectAltName", "DNS:localhost"))
c.add_extension(ef.create_extension("extendedKeyUsage", "serverAuth"))
c.sign(ca_key, "SHA256")
puts "RSA2048_PEM = <<~PEM\n#{k.private_to_pem}PEM"
puts "RSA_LEAF_PEM = <<~PEM\n#{c.to_pem}PEM"
