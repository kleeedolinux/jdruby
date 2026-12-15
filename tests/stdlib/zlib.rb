require "zlib"
require "stringio"
s = "hello hello hello hello " * 20
d = Zlib::Deflate.deflate(s)
p d.bytesize < s.bytesize, Zlib::Inflate.inflate(d) == s, d.encoding
p Zlib.crc32("abc"), Zlib.adler32("abc"), Zlib.crc32("")
g = Zlib.gzip("gzipped text")
p g.bytes.first(2), Zlib.gunzip(g)
io = StringIO.new("".b)
gz = Zlib::GzipWriter.new(io)
gz.mtime = Time.at(0)
gz.orig_name = "a.txt"
gz.puts "line 1"
gz.write "line 2\n"
gz.finish
r = Zlib::GzipReader.new(StringIO.new(io.string))
p r.orig_name, r.mtime.to_i, r.gets, r.read
p Zlib::GzipReader.wrap(StringIO.new(io.string)) { |x| x.readlines }
begin
  Zlib::Inflate.inflate("garbage")
rescue Zlib::Error => e
  p e.class
end
begin
  Zlib::GzipReader.new(StringIO.new("nope"))
rescue Zlib::GzipFile::Error => e
  p e.class, e.message
end
z = Zlib::Deflate.new(Zlib::BEST_COMPRESSION)
out = z.deflate("abc" * 100) + z.finish
p Zlib.inflate(out).size
