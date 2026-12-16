# Struct-like object, plain form (annotated twin: point_annot.rb).
class Pt
  attr_reader :x, :y

  def initialize(x, y)
    @x = x
    @y = y
  end

  def dist2(px, py)
    dx = @x - px
    dy = @y - py
    dx * dx + dy * dy
  end
end

def run(n)
  pts = Array.new(64) { |i| Pt.new(i * 0.5, i * 0.25) }
  s = 0.0
  i = 0
  while i < n
    s += pts[i & 63].dist2(1.0, 2.0)
    i += 1
  end
  s
end

p run(10_000_000)
