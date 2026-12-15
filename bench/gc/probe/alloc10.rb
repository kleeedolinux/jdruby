class Pt
  attr_reader :x, :y
  def initialize(x, y) = (@x, @y = x, y)
  def +(o) = Pt.new(@x + o.x, @y + o.y)
end
acc = Pt.new(0, 0)
one = Pt.new(1, 2)
i = 0
while i < 150_000_000
  acc = acc + one
  i += 1
end
arrs = 0
3_000_000.times { |k| arrs += [k, k + 1, k + 2].size }
p acc.x, acc.y, arrs
