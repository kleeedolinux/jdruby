# Zlib::GzipWriter#flush (Z_SYNC_FLUSH) hands the compressed bytes written so far to the
# underlying IO at once (rack Deflater streams each body part; spec_deflater client abort)
require "stringio"
require "zlib"
class Sink
  attr_reader :calls
  def initialize = @calls = []
  def write(s)
    @calls << s.bytesize
    s.bytesize
  end
end
io = Sink.new
gz = Zlib::GzipWriter.new(io)
gz.mtime = 1
gz.write("foo")
gz.flush
n1 = io.calls.size
gz.write("bar")
gz.flush
n2 = io.calls.size
gz.close
p [n1 > 0, n2 > n1]
data = io.calls
inf = Zlib::Inflate.new(32 + Zlib::MAX_WBITS)
out = +""
s = Sink.new
gz2 = Zlib::GzipWriter.new(Class.new { def initialize(o) = @o = o; def write(x) = (@o << x; x.bytesize) }.new(out))
gz2.write("foo"); gz2.flush
p inf.inflate(out.dup)

# Deflate streaming: SYNC_FLUSH output is a valid prefix; << buffers until deflate/finish
d = Zlib::Deflate.new
a = d.deflate("hello ", Zlib::SYNC_FLUSH)
p a.bytesize > 0, Zlib::Inflate.new.inflate(a)
d << "big " << "world"
b = d.finish
p Zlib::Inflate.inflate(a + b)
p Zlib::Inflate.inflate(Zlib::Deflate.deflate("x" * 1000)).bytesize
g = StringIO.new
w = Zlib::GzipWriter.new(g); w.mtime = 5; w.write("abc" * 100); w.print("z"); p w.pos; w.close
p Zlib.gunzip(g.string).bytesize, g.string.byteslice(4, 4).unpack1("V")
p Zlib.gunzip(Zlib.gzip("q" * 70000)).bytesize
