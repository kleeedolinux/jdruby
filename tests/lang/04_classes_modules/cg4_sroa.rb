# cg4: scalar replacement of fresh objects (jdruby-opt sroa.rs). Objects that
# only flow through inlined code are never allocated; every way of escaping
# must still see a real object with the right ivars.
class V
  attr_reader :a, :b
  def initialize(a, b)
    @a = a
    @b = b
  end
  def +(o) = V.new(@a + o.a, @b + o.b)
  def sum = @a + @b
end

# fully virtual
acc = V.new(0, 0)
one = V.new(1, 2)
i = 0
while i < 2000
  acc = acc + one
  i += 1
end
p [acc.a, acc.b, acc.sum]

# escapes: ivar, global, array store, closure, return, exception, identity
class Box
  attr_accessor :v
end
bx = Box.new
store = []
keep = nil
i = 0
while i < 5
  t = V.new(i, i) + one
  case i
  when 0 then bx.v = t
  when 1 then $g = t
  when 2 then store << t
  when 3 then keep = -> { t }
  when 4 then p t.equal?(t), t.frozen?, t.instance_variables
  end
  i += 1
end
p bx.v.sum, $g.sum, store[0].sum, keep.call.sum
p bx.v.inspect.sub(/0x\h+/, "X")

def mk(k) = V.new(k, k) + V.new(1, 1)
p mk(3).sum, mk(4).instance_variable_get(:@b)

begin
  i = 0
  while i < 3
    w = V.new(i, 0) + one
    raise ArgumentError, w.sum.to_s if i == 2
    i += 1
  end
rescue ArgumentError => e
  p e.message
end

# object_id / identity across a loop
x = V.new(5, 5)
y = x
i = 0
while i < 3
  y = y + one
  i += 1
end
p x.equal?(y), y.sum, x.object_id == x.object_id

# redefining the method mid-loop: the virtual accumulator is materialised
acc = V.new(0, 0)
i = 0
while i < 10
  if i == 5
    class V
      def +(o) = V.new(@a - o.a, @b - o.b)
    end
  end
  acc = acc + one
  i += 1
end
p [acc.a, acc.b]

# a non-V receiver at the same site
class Num
  def initialize(n) = (@n = n)
  def +(o) = Num.new(@n + 10)
  def a = @n
  def b = 0
end
acc = Num.new(0)
3.times { acc = acc + one }
p acc.a
