a = [5, -3, 9, 9, 0, -3]
p a.max, a.min
p (1..1000).to_a.max, (1..1000).to_a.min
b = Array.new(100) { |i| (i * 37) % 101 - 50 }
p b.max, b.min
b[3] = "x"
begin
  p b.max
rescue => e
  p e.class
end
c = [1, 2, 3]
c << 2**70
p c.max, c.min
p [].max, [].min
p [4, 1].max(1), [4, 1].min { |x, y| y <=> x }
p [1.5, -2.0, 3.25].max, [1.5, -2.0, 3.25].min
