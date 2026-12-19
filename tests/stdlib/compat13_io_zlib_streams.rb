require "zlib"
require "stringio"
require "tempfile"

def returned
  yield
rescue StandardError => e
  [e.class, e.message]
end

# Drain the common prefix before copying. The reference extension cannot
# safely copy a stream with a live output buffer.
a = Zlib::Deflate.new
a.avail_out = 300
p a.avail_out
prefix = a.deflate("common ", Zlib::SYNC_FLUSH)
b = a.dup
a << "first"
p Zlib.inflate(prefix + a.finish)
a.close
b << "second"
p Zlib.inflate(prefix + b.finish)
b.close

stream = Zlib.deflate("payload")
p Zlib.inflate(stream + "trailing")
z = Zlib::Inflate.new
p [z.inflate(stream + "suffix"), z.avail_in, z.flush_next_in]
p [z.inflate("more"), z.flush_next_out, z.finish]
z.close

data = ("line one\nline two\n" * 500).b
Tempfile.create("checksums") do |file|
  file.write(data)
  file.rewind
  p [Zlib.crc32(file) == Zlib.crc32(data), file.pos]
  file.rewind
  p [Zlib.adler32(file, 123) == Zlib.adler32(data, 123), file.pos]
end

packed = Zlib.gzip(data, level: 0)
io = StringIO.new(packed)
gz = Zlib::GzipReader.new(io)
p [io.pos < io.size, gz.crc, gz.pos, gz.unused]
p [gz.readpartial(4), gz.crc == Zlib.crc32("line"), gz.pos]
gz.ungetc("ab")
p [gz.pos, gz.read(1), gz.getbyte, gz.crc == Zlib.crc32("line")]
p [gz.gets, $_, gz.lineno]
gz.rewind
p [gz.pos, gz.read == data, gz.crc == Zlib.crc32(data), gz.eof?, gz.unused]
p [gz.finish.equal?(io), io.closed?, gz.closed?, gz.unused, returned { gz.to_io }]

full = Zlib.gzip("line 1\nline 2\n") + Zlib.gzip("line 3\n")
io = StringIO.new(full)
p [Zlib::GzipReader.zcat(io), io.pos == io.size]
io.rewind
lines = []
p Zlib::GzipReader.zcat(io) { |l| lines << l }
p lines

# Headers and compressed data split at arbitrary byte boundaries.
class ShortInput
  def initialize(data) = @io = StringIO.new(data)
  def readpartial(n) = @io.readpartial([n, 3].min)
  def seek(*args) = @io.seek(*args)
end

io = StringIO.new("".b)
writer = Zlib::GzipWriter.new(io)
writer.orig_name = "abc.txt\0ignore"
writer.comment = "comment"
writer.mtime = "23"
p [writer.orig_name, writer.orig_name.encoding, writer.mtime.to_i]
writer.write("A\u00e9B\n\u03a9Z")
writer.finish
reader = Zlib::GzipReader.new(ShortInput.new(io.string), external_encoding: "UTF-8")
p [reader.orig_name, reader.comment, reader.mtime.to_i]
p [reader.gets(2), reader.gets, reader.getc, reader.read]
reader.rewind
chars = []
p [reader.each_char { |c| chars << c }, chars, reader.pos]
reader.finish

# A bad footer is checked on a read past EOF, #unused, or #finish.
packed = Zlib.gzip("payload")
crc = packed.dup
crc.setbyte(-8, crc.getbyte(-8) ^ 1)
length = packed.dup
length.setbyte(-4, 0)
[crc, length, packed.byteslice(0...-8)].each do |broken|
  reader = Zlib::GzipReader.new(StringIO.new(broken))
  p [reader.read, reader.eof?, returned { reader.read }]
  reader.close
  p returned { Zlib.gunzip(broken) }
end
gz = Zlib::GzipReader.new(StringIO.new(packed + "tail"))
p [gz.read, gz.unused, gz.eof?]
gz.close
begin
  Zlib::GzipReader.new(StringIO.new("not a gzip stream"))
rescue Zlib::GzipFile::Error => error
  p [error.message, error.input]
end
