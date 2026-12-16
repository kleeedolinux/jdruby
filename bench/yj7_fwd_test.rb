# yj7: `(...)` forwarding methods with frame blocks. Output must equal CRuby.
class Sink
  def initialize; @kept = []; end
  def each_y(*a, **k) = yield(a, k)
  def keep(*a, &b) = (@kept << b; b.call(*a))
  def kept = @kept
end
class Fwd
  def initialize(s) = @s = s
  def y(...) = @s.each_y(...)
  def k(...) = @s.keep(...)
  def nested(...) = [1].map { @s.each_y(...) }
  def twice(...) = [y(...), y(...)]
end
s = Sink.new
f = Fwd.new(s)
def run(f, s)
  x = 10
  r = []
  r << f.y(1, a: 2) { |a, k| x += 1; [a, k, x] }
  r << f.k(3) { |v| x += v; x }
  r << f.nested(4) { |a, k| x += a[0]; x }
  r << f.twice(5) { |a, _| x += a[0] }
  x += 100
  r << s.kept.map { |b| b.call(1) }
  r << x
  r
end
p run(f, s)
p run(f, s)
GC.start
p s.kept.map { |b| b.call(0) }

# Proc#call / define_method bodies receiving a frame block
$keep = []
STORE = proc { |x, &b| $keep << b; b.call(x) }
PLAIN = proc { |x| x * 2 }
LAM = ->(x, &b) { $keep << b; b.(x) }
class DM
  define_method(:store) { |x, &b| $keep << b; b.call(x) }
  define_method(:plain) { |x| block_given? ? :bg : x }
  define_method(:fwd) { |x, &b| [1].map { b.call(x) } }
end
def pc(o)
  v = 1
  r = []
  r << STORE.call(2) { |y| v += y }
  r << PLAIN.call(3) { |y| v += 100 }
  r << LAM.call(4) { |y| v += y }
  r << o.store(5) { |y| v += y }
  r << o.plain(6) { |y| v += y }
  r << o.fwd(7) { |y| v += y }
  r << STORE.(8) { |y| v += y }
  r << STORE[9] { |y| v += y }
  v += 1000
  r << $keep.map { |b| b.call(1) }
  r << v
end
p pc(DM.new)
GC.start
p $keep.map { |b| b.call(0) }
