# Differential: AES-CBC PKCS#7 padding round trips for every length and bad-padding rejection.
require "openssl"
key = "k" * 32
iv = "i" * 16
ok = (1..40).all? do |len|
  pt = "x" * len
  e = OpenSSL::Cipher.new("aes-256-cbc").encrypt
  e.key = key; e.iv = iv
  ct = e.update(pt) + e.final
  d = OpenSSL::Cipher.new("aes-256-cbc").decrypt
  d.key = key; d.iv = iv
  d.update(ct) + d.final == pt
end
p ok
# raw blocks whose last byte is 0, 17, a wrong pad run, or a full valid 16-byte pad
[[0] * 16, [17] * 16, [1] * 13 + [3, 2, 3], [16] * 16, [5] * 11 + [4] * 5].each do |blk|
  e = OpenSSL::Cipher.new("aes-256-cbc").encrypt
  e.key = key; e.iv = iv; e.padding = 0
  ct = e.update(blk.pack("C*")) + e.final
  d = OpenSSL::Cipher.new("aes-256-cbc").decrypt
  d.key = key; d.iv = iv
  r = begin
    (d.update(ct) + d.final).bytesize
  rescue OpenSSL::Cipher::CipherError => x
    x.message
  end
  p r
end
