# IO#pwrite, IO#advise, IO.pipe encodings (CRuby 4.0.9)
require "tmpdir"
Dir.mktmpdir do |d|
  fn = File.join(d, "p.txt")
  File.open(fn, "w+") do |f|
    p f.pwrite("foo", 0), f.pwrite("bar", 3), f.pos
    p f.pread(6, 0)
    o = Object.new
    def o.to_s = "zz"
    p f.pwrite(o, 1), f.pread(6, 0)
    p((f.pwrite("x", -1) rescue $!.class))
    p((f.pwrite("x", Object.new) rescue [$!.class, $!.message]))
    p f.advise(:normal), f.advise(:sequential, 0, 10), f.advise(:willneed)
    p((f.advise("normal") rescue [$!.class, $!.message]))
    begin; f.advise(:foo); rescue NotImplementedError => e; p [e.class, e.message]; end
  end
  File.open(fn, "r") { |f| p((f.pwrite("x", 0) rescue [$!.class, $!.message])) }
  f = File.open(fn); f.close
  p((f.pwrite("x", 0) rescue [$!.class, $!.message]))
  p((f.advise(:normal) rescue [$!.class, $!.message]))
end
r, w = IO.pipe("UTF-16BE", "UTF-8")
p r.external_encoding, r.internal_encoding, w.external_encoding
r.close; w.close
r, w = IO.pipe("ISO-8859-1:UTF-8")
p r.external_encoding, r.internal_encoding
r.close; w.close
r, w = IO.pipe(Encoding::UTF_16BE, Encoding::UTF_8)
p r.external_encoding, r.internal_encoding
r.close; w.close
r, w = IO.pipe("ISO-8859-1", "UTF-8", invalid: :replace)
p r.external_encoding
r.close; w.close
Encoding.default_internal = Encoding::UTF_8
r, w = IO.pipe
p r.external_encoding, r.internal_encoding
r.close; w.close
r, w = IO.pipe(binmode: true)
p r.binmode?, w.binmode?, r.external_encoding, r.internal_encoding
r.close; w.close
Encoding.default_internal = nil
r, w = IO.pipe
p r.external_encoding, r.internal_encoding
r.close; w.close
r, w = IO.pipe(binmode: true)
p r.binmode?, w.binmode?, r.external_encoding
w << "\xff\n".b; w.close
p r.read.encoding
r.close
r, w = IO.pipe(invalid: :replace)
p r.external_encoding
r.close; w.close
