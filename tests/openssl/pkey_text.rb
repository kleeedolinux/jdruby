# Differential: PKey#to_text for RSA / EC (private and public), new digests.
require "openssl"
require_relative "_fixtures"

rsa = OpenSSL::PKey::RSA.new(RSA_PEM)
puts rsa.to_text
puts rsa.public_key.to_text
[EC_PEM, EC384_PEM].each do |pem|
  ec = OpenSSL::PKey.read(pem)
  puts ec.to_text
  puts OpenSSL::PKey.read(ec.public_to_pem).to_text
end
%w[SHA224 SHA512-256 SHA3-256 SHA3-384].each do |n|
  d = OpenSSL::Digest.new(n)
  d << "a" * 200
  p [n, d.name, d.hexdigest[0, 20], d.block_length, OpenSSL::HMAC.new("k", n).update("x").hexdigest[0, 16]]
  p rsa.public_key.verify(n, rsa.sign(n, "msg"), "msg") rescue p $!.class
end
