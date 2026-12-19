require "zlib"
require "stringio"

# The low 32 bits describe valid levels and window sizes. An oversized
# value still needs to raise before reaching the native stream.
[[Zlib::Deflate, 1], [Zlib::Inflate, 15]].each do |klass, bits|
  begin
    stream = klass.new((1 << 32) + bits)
    stream.close
    p :wrapped
  rescue StandardError => error
    p error.class
  end
end

dictionary = "the quick brown fox "
body = dictionary * 4 + "jumps"
d = Zlib::Deflate.new
d.set_dictionary(dictionary)
d << body
packed = d.finish
p [d.adler == Zlib.adler32(body), d.total_out == packed.bytesize]
d.close
z = Zlib::Inflate.new
begin
  z << packed
rescue Zlib::NeedDict => error
  p [error.class, z.adler == Zlib.adler32(dictionary)]
  z.set_dictionary(dictionary)
end
p z.finish == body
z.reset
z << Zlib.deflate("test")
p [z.flush_next_out, z.flush_next_out, z.finished?]
z.close

z = Zlib::Inflate.new
first = nil
z.inflate(Zlib.deflate("x" * 40_000)) { |chunk| first = chunk.bytesize; break }
p [first, z.inflate(nil).bytesize]
z.close
p Zlib.crc32_combine(Zlib.crc32("ab"), Zlib.crc32("cd"), 2) == Zlib.crc32("abcd")
p Zlib.adler32_combine(Zlib.adler32("ab"), Zlib.adler32("cd"), 2) == Zlib.adler32("abcd")

io = StringIO.new("".b)
writer = Zlib::GzipWriter.new(io)
writer.mtime = 1
writer.orig_name = "log"
writer.comment = "compressed"
writer.write("")
begin
  writer.mtime = 0
rescue Zlib::GzipFile::Error => error
  p error.message
end
writer.write("\n\nfoo\n\n\n\nbar\n\n\n")
writer.finish
begin
  writer.orig_name
rescue Zlib::GzipFile::Error => error
  p error.message
end

io.rewind
reader = Zlib::GzipReader.new(io, external_encoding: "UTF-8")
p [reader.mtime.to_i, reader.orig_name, reader.comment]
reader.ungetc("\u00e9")
p [reader.pos, reader.each_char.next, reader.pos]
p [reader.gets(""), reader.gets(""), reader.eof?]
reader.rewind
reader.ungetbyte(65)
p [reader.pos, reader.each_byte.next, reader.pos]
reader.close
