# activestorage DiskService#ensure_integrity_of + Blob#compute_checksum_in_chunks.
# All three lines must be equal (CRuby: XrY7u+Ae7tCTyyK7j1rNww== x3)
require "openssl"
require "digest"
f = File.join(__dir__, "openssl_digest_file.txt")
File.binwrite(f, "hello world")
p OpenSSL::Digest::MD5.file(f).base64digest
d = OpenSSL::Digest::MD5.new
File.open(f, "rb") { |io| while (c = io.read(5)); d << c; end }
p d.base64digest
p Digest::MD5.base64digest("hello world")
File.delete(f)
