# Method calls on a plain class, plain form (annotated twin: sealed_annot.rb).
class Vec2
  attr_reader :x, :y

  def initialize(x, y)
    @x = x
    @y = y
  end

  def dot(o) = @x * o.x + @y * o.y

  def scaled_x(k) = @x * k
end

def bench(n)
  a = Vec2.new(3, 4)
  b = Vec2.new(5, 6)
  s = 0
  i = 0
  while i < n
    s += a.dot(b) + a.scaled_x(i & 7)
    i += 1
  end
  s
end

p bench(20_000_000)
