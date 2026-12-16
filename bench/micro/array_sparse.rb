# Sparse fills: large holes and mostly-nil arrays.
s = 0
20.times do |r|
  a = []
  a[1_000_000 + r] = r
  a[10] = 1
  s += a.size + a.compact.size
  b = Array.new(500_000)
  (0...500_000).step(1000) { |i| b[i] = i }
  s += b.compact.sum + b.count(nil)
end
p s
