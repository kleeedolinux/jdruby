# compat7: Marshal.load freeze: / proc semantics (CRuby r_leave / r_post_proc)
s = Marshal.load(Marshal.dump("foo"), freeze: true)
p s.frozen?
a = Marshal.load(Marshal.dump(["foo", "foobar", "foobar", [1]]), freeze: true)
p a.frozen?, a[0].frozen?, a[3].frozen?, a[1].equal?(a[2])
seen = []
r = Marshal.load(Marshal.dump(["foo", 5, [true]]), ->(o) { seen << [o, o.frozen?]; o })
p r, seen
up = ->(o) { o.is_a?(String) ? o.upcase : o }
r = Marshal.load(Marshal.dump("foo"), up)
p r
r = Marshal.load(Marshal.dump(["a", "b"]), up)
p r
r = Marshal.load(Marshal.dump("foo"), up, freeze: true)
p r, r.frozen?
x = Marshal.load(Marshal.dump(["x"]), ->(o) { o })
p x[0].frozen?
h = Marshal.load(Marshal.dump({"k" => "v"}), freeze: true)
p h.frozen?, h.keys[0].frozen?, h["k"].frozen?
p Marshal.load(Marshal.dump(Struct.new(:a).name ? 1 : :sym), freeze: true)
b = Marshal.load(Marshal.dump("bin".b), freeze: true)
p b.frozen?, b.encoding
p Marshal.load(Marshal.dump("bin".b), :freeze.to_proc).frozen?
p Marshal.load(Marshal.dump(["x".b, "x".b]), freeze: true).then { |a| [a[0].frozen?, a[0].equal?(a[1])] }
class C7U; def initialize(v) = @v = v; def _dump(_) = @v.b; def self._load(s) = new(s); attr_reader :v; end
u = Marshal.load(Marshal.dump(C7U.new("q")), freeze: true)
p u.frozen?
calls = []
Marshal.load(Marshal.dump([C7U.new("r"), "s".b]), ->(o) { calls << o.class; o })
p calls
o = Object.new
o.instance_variable_set(:@v, "iv")
l = Marshal.load(Marshal.dump(o), freeze: true)
p l.frozen?, l.instance_variable_get(:@v).frozen?
["\x04\x08c\x0bKernel", "\x04\x08m\x0bString", "\x04\x08c\x0bString", "\x04\x08m\x0bKernel"].each { |d| begin; p Marshal.load(d.b); rescue ArgumentError => e; p e.message; end }
