# Marshal: compare_by_identity hashes (C:Hash wrapper), old float dumps with a
# NUL + mantissa tail, EOFError from an empty stream, binmode on the stream
require "stringio"
h = {a: 1}.compare_by_identity
s = Marshal.dump(h)
p s
x = Marshal.load(s)
p [x, x.compare_by_identity?]
class HS < Hash; end
hs = HS.new.compare_by_identity
hs[:k] = 2
s = Marshal.dump(hs)
p s
y = Marshal.load(s)
p [y.class, y, y.compare_by_identity?]
p Marshal.load(Marshal.dump(HS.new)).compare_by_identity?
p Marshal.load("\x04\bf\x138323434.342\x00\xB8\xC0")
p Marshal.load("\x04\bf\x1a1.0799999999999912\x00\xE0Q")
begin
  Marshal.load(StringIO.new(""))
rescue EOFError => e
  p [e.class, e.message]
end
begin
  Marshal.load("")
rescue ArgumentError => e
  p e.message
end
io = StringIO.new(Marshal.dump(:sym))
def io.binmode = (($bm = true); self)
p Marshal.load(io), $bm

# ivars on Hash / Struct, _dump String ivars, Regexp encodings, class names
h = {}
h.instance_variable_set(:@a, 1)
p Marshal.dump(h)
x = Marshal.load(Marshal.dump(h)); p x.instance_variable_get(:@a)
S1 = Struct.new(:m)
s = S1.new(3); s.instance_variable_set(:@iv, :q)
p Marshal.dump(s)
y = Marshal.load(Marshal.dump(s)); p [y.m, y.instance_variable_get(:@iv)]
class UD; def _dump(_) = "d".b.tap { |z| z.instance_variable_set(:@foo, "bar") }; def self._load(s) = new; end
u = UD.new
p Marshal.dump([u, u])
p Marshal.dump(/\x00/n), Marshal.dump(/a/), Marshal.dump(Regexp.new("\x00".encode("UTF-8")))
r = Regexp.new("z"); r.instance_variable_set(:@w, 1); p Marshal.dump(r)
begin; Marshal.dump(Module.new); rescue TypeError => e; p e.message[/anonymous \w+/]; end
module MÄ; end
p Marshal.dump(MÄ), Marshal.load(Marshal.dump(MÄ))

# a stream is read only as far as one object (two objects from one pipe/StringIO)
sio = StringIO.new(Marshal.dump([1, "a"]) + Marshal.dump({b: 2}))
p Marshal.load(sio), Marshal.load(sio), sio.eof?
r, w = IO.pipe
Marshal.dump(:first, w)
p Marshal.load(r)
Marshal.dump(2**70, w); w.close
p Marshal.load(r)
begin; Marshal.load(r); rescue EOFError => e; p e.class; end
begin; Marshal.load(StringIO.new("\x04\x08[")); rescue EOFError => e; p e.message; end
