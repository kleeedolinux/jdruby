class P3
  attr_accessor :x, :y, :z
  def initialize = (@x, @y, @z = 1, 2, 3)
  def step
    @x = @y + @z
    @y = @z + @x
    @z = (@x + @y) & 1023
  end
end
o = P3.new
i = 0
while i < 20_000_000
  o.step
  o.x = o.y & 255
  i += 1
end
p o.x, o.y, o.z
