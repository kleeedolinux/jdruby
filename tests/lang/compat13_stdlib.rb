require "cgi/escape"
require "digest"
require "digest/bubblebabble"
require "digest/sha2"
require "securerandom"

part = Object.new
def part.to_str = "a b+%20/%Q"
p [CGI.escape(part), CGI.escapeURIComponent(part), CGI.unescape(part), CGI.unescapeURIComponent(part)]
p [CGI.unescapeURIComponent("%FF".b).encoding, CGI.unescape_uri_component("%2F+"), CGI.escape_uri_component("a b")]
p [Digest.hexencode(part), Digest.bubblebabble(part)]
p Digest::Instance.instance_method(:<<) == Digest::Instance.instance_method(:update)
digest = Digest::SHA256.new << "abc"
p [digest == digest.dup, digest.digest_length, digest == Digest::SHA256.hexdigest("abc")]
p [0, 1, 7, 8, 15].map { |n| Random.new(95).bytes(n).bytes }
p [0, 1, 7, 8, 15].map { |n| data = Random.urandom(n); [data.bytesize, data.encoding] }
p [(Random.urandom(-1) rescue $!.class), (Random.new.bytes(-1) rescue $!.class)]
[CGI.method(:escapeURIComponent), CGI.method(:unescapeURIComponent), Digest.method(:hexencode), Digest.method(:bubblebabble)].each do |f|
  p [nil, 7].map { |x| begin f.call(x); :unexpected; rescue => e; e.class; end }
end
large = (1 << 140) + 41
[large..large + 12, -large...-large + 17, 0...large].each do |range|
  p Array.new(10) { SecureRandom.random_number(range) }.all? { |n| n.is_a?(Integer) && range.cover?(n) }
end
begin
  SecureRandom.random_number(Object.new)
rescue => e
  p e.class
end
formatter = Object.new.extend(Random::Formatter)
def formatter.bytes(n) = "\x01".b * n
p [formatter.random_number(17), formatter.random_number(1 << 130), formatter.rand(large...large + 2)]
def formatter.bytes(n) = "".b
begin
  formatter.random_number(2)
rescue => e
  p [e.class, e.message]
end
