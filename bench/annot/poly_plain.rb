# Polymorphic receiver (two classes at one call site), plain form
# (annotated twin: poly_annot.rb).
class Sq
  def initialize(s) = @s = s
  def area(k) = @s * @s * k
end

class Rect
  def initialize(w, h)
    @w = w
    @h = h
  end
  def area(k) = @w * @h * k
end

def bench(n)
  shapes = [Sq.new(3), Rect.new(2, 5)]
  s = 0
  i = 0
  while i < n
    s += shapes[i & 1].area(i & 3)
    i += 1
  end
  s
end

p bench(10_000_000)
