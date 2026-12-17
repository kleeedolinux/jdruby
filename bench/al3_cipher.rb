# al3: OpenSSL::Cipher for the AES names parsed once (lib/openssl.rb AES_SPEC)
require "openssl"
%w[aes-128-gcm aes-256-gcm aes-256-cbc aes-128-ctr aes-192-ecb AES-256-GCM aes256 aes-256-cbc].each do |n|
  c = OpenSSL::Cipher.new(n)
  p [n, c.name, c.name.frozen?, c.key_len, c.iv_len, c.block_size]
  c.encrypt
  c.key = "k" * c.key_len
  c.iv = "i" * c.iv_len if c.iv_len > 0
  c.auth_data = "ad" if n.downcase.include?("gcm")
  ct = c.update("hello world, a secret message") + c.final
  tag = n.downcase.include?("gcm") ? c.auth_tag : nil
  p [ct.unpack1("H*"), tag&.unpack1("H*"), ct.encoding]
  d = OpenSSL::Cipher.new(n)
  d.decrypt
  d.key = "k" * d.key_len
  d.iv = "i" * d.iv_len if d.iv_len > 0
  if tag
    d.auth_tag = tag
    d.auth_data = "ad"
  end
  p d.update(ct) + d.final
end
c = OpenSSL::Cipher.new("aes-256-gcm")
c.encrypt
c.key = "k" * 32
p c.update("x").bytesize, c.final.bytesize, c.auth_tag.bytesize
n = +"aes-256-gcm"
c2 = OpenSSL::Cipher.new(n)
n << "x"
p c2.name
p((OpenSSL::Cipher.new("aes-999-gcm") rescue $!.class))
