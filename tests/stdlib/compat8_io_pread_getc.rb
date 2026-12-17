# IO#pread buffers/EOF, IO#getc/readchar with multibyte external + internal encodings
require "tmpdir"
Dir.mktmpdir do |d|
  fn = File.join(d, "p.txt")
  File.binwrite(fn, "1234567890")
  File.open(fn) do |f|
    s = f.pread(3, 4)
    p s, s.encoding, f.pos
    buf = +"foo"
    r = f.pread(3, 1, buf)
    p r, r.equal?(buf), buf.encoding
    p f.pread(1, 0, buf), f.pread(0, 0, buf), buf
    p f.pread(20, 5, buf)
    p((f.pread(-1, 0) rescue [$!.class, $!.message]))
    p((f.pread(1, 0, Object.new) rescue [$!.class, $!.message]))
    p((f.pread(1, 100) rescue $!.class))
    buf = +"keep"
    p((f.pread(1, 100, buf) rescue $!.class), buf)
  end
  e = File.join(d, "e.txt")
  File.binwrite(e, "\xA4\xA2\xA4\xA4a".b)
  File.open(e, "r:EUC-JP") { |f| c = f.getc; p c, c.encoding, f.readchar.bytes, f.readchar }
  File.open(e, "r:EUC-JP:UTF-8") { |f| c = f.readchar; p c, c.encoding }
  File.open(e, external_encoding: "EUC-JP", internal_encoding: "UTF-8") { |f| p f.getc }
  File.open(e, "rb") { |f| p f.getc }
  u = File.join(d, "u.txt")
  File.binwrite(u, "héllo")
  File.open(u) { |f| p f.getc, f.getc, f.getc }
end
