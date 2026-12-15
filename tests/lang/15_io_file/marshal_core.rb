def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
S = Struct.new(:a, :b)
class Pt; attr_accessor :x, :y; def initialize(x, y) = (@x, @y = x, y); def ==(o) = o.is_a?(Pt) && x == o.x && y == o.y; end
class UD; attr_reader :v; def initialize(v) = @v = v; def marshal_dump = [@v * 2]; def marshal_load(a) = @v = a[0]; end
t { [nil, true, false, 0, 1, -1, 122, 123, -124, 256, 2**30, -(2**30) - 1, 2**70].map { Marshal.dump(_1).bytes } }
t { [1.5, -0.0, 1e100, 1.0e-5, 1.0 / 3, 100.0, Float::INFINITY].map { Marshal.dump(_1).bytes } }
t { ["", "abc", "héllo", "b\xff".b, :sym, :"héllo", [1, [2]], {a: 1, "b" => [2]}].map { Marshal.dump(_1).bytes } }
t { [1..5, 1...5, Rational(3, 4), Complex(1, 2), S.new(1, "x"), Pt.new(1, [2]), String, Comparable, /ab+c/i].map { Marshal.dump(_1).bytes } }
t { v = [nil, 2**70, -3.25, "s", :t, [1, {k: [2]}], 1..2, S.new(3, 4), Pt.new(5, 6), Rational(1, 3), Complex(2, -1), Set[1, 2]]; Marshal.load(Marshal.dump(v)) == v }
t { str = "shared"; r = Marshal.load(Marshal.dump([str, str])); r[0].equal?(r[1]) }
t { Marshal.load(Marshal.dump(UD.new(5))).v }
t { Marshal.load(Marshal.dump(RuntimeError.new("boom"))).message }
t { Marshal.dump(proc {}) }
begin; Marshal.dump(Class.new.new); rescue TypeError => e; p e.message[0, 26]; end
t { Marshal.load("\x04\x09i\x06") }
t { Marshal.load(Marshal.dump([1, 2]), ->(x) { x.is_a?(Integer) ? x * 10 : x }) }
t { Marshal.load(Marshal.dump(["a"]), freeze: true).frozen? }
t { h = Hash.new(0); h[:a] = 1; c = Marshal.load(Marshal.dump(h)); [c, c[:zz]] }
t { Marshal.load(Marshal.dump("x".encode("US-ASCII"))).encoding.to_s }
t { deep = [[[[[1]]]]]; Marshal.load(Marshal.dump(deep)) == deep }
t { Marshal.dump([[1]], 1) }
