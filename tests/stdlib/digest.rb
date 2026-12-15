require "digest"
require "digest/bubblebabble"

%w[MD5 SHA1 SHA256 SHA384 SHA512 RMD160].each do |n|
  c = Digest.const_get(n)
  p [n, c.hexdigest(""), c.hexdigest("abc"), c.base64digest("abc"), c.digest("abc").bytesize]
  d = c.new
  d << "a"
  d.update("bc")
  p d.hexdigest == c.hexdigest("abc"), d.to_s.size, d.digest_length, d.block_length, d.size
  e = d.dup
  e << "d"
  p d.hexdigest == c.hexdigest("abc"), e.hexdigest == c.hexdigest("abcd")
  p d.hexdigest!, d.hexdigest == c.hexdigest("")
  p d == c.hexdigest(""), d == c.new, d.new.hexdigest == c.hexdigest("")
end
p Digest::SHA256.new.inspect
p Digest::SHA2.new(512).hexdigest("x") == Digest::SHA512.hexdigest("x"), Digest::SHA2.new.inspect
p Digest::SHA256.hexdigest("a" * 1_000_000)
p Digest::MD5.file(__FILE__).hexdigest == Digest::MD5.hexdigest(File.binread(__FILE__))
p Digest::SHA1.file(__FILE__).hexdigest.size
p Digest.hexencode("\x01\xff"), Digest::MD5.bubblebabble("abc"), Digest.bubblebabble("")
p Digest(:MD5), Digest::SHA256.digest("x").encoding
begin
  Digest::Base.new
rescue NotImplementedError => e
  p e.message
end
class MyDigest < Digest::Class; end
begin
  MyDigest.new.update("x")
rescue RuntimeError => e
  p e.message
end
begin
  Digest::Foo
rescue LoadError => e
  p e.class
end
require "digest/md5"
p Digest::MD5.hexdigest("The quick brown fox jumps over the lazy dog")
