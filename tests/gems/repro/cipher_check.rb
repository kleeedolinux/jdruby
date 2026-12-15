# OpenSSL::Cipher vs Python `cryptography` (tests/gems/repro/cipher_check.py prints the
# same lines); the reference ruby on the box has no openssl, so this is the cross-check.
#   jdruby -O0 cipher_check.rb > a; python3 -I cipher_check.py > b; diff a b
require "openssl"
key = (0...32).map(&:chr).join.b
iv16 = (100...116).map(&:chr).join.b
iv12 = (200...212).map(&:chr).join.b
pt = ("The quick brown fox jumps over the lazy dog. " * 3).b
hex = ->(s) { s.unpack1("H*") }
[16, 24, 32].each do |kl|
  k = key[0, kl]
  %w[cbc ctr ecb].each do |m|
    c = OpenSSL::Cipher.new("aes-#{kl * 8}-#{m}").encrypt
    c.key = k
    c.iv = iv16 unless m == "ecb"
    ct = c.update(pt[0, 7]) + c.update(pt[7..]) + c.final
    d = OpenSSL::Cipher.new("aes-#{kl * 8}-#{m}").decrypt
    d.key = k
    d.iv = iv16 unless m == "ecb"
    back = d.update(ct[0, 20]) + d.update(ct[20..]) + d.final
    puts "#{kl * 8}-#{m} #{hex.(ct)} #{back == pt}"
  end
  [iv12, iv16].each do |iv|
    c = OpenSSL::Cipher.new("aes-#{kl * 8}-gcm").encrypt
    c.key = k
    c.iv = iv
    c.auth_data = "hdr"
    ct = c.update(pt[0, 5]) + c.update(pt[5..]) + c.final
    tag = c.auth_tag
    d = OpenSSL::Cipher.new("aes-#{kl * 8}-gcm").decrypt
    d.key = k
    d.iv = iv
    d.auth_tag = tag
    d.auth_data = "hdr"
    back = d.update(ct) + d.final
    bad = OpenSSL::Cipher.new("aes-#{kl * 8}-gcm").decrypt
    bad.key = k; bad.iv = iv; bad.auth_tag = tag.reverse; bad.auth_data = "hdr"
    ok = begin; bad.update(ct); bad.final; "accepted"; rescue OpenSSL::Cipher::CipherError; "rejected"; end
    puts "#{kl * 8}-gcm-iv#{iv.bytesize} #{hex.(ct)} #{hex.(tag)} #{back == pt} #{ok}"
  end
end
