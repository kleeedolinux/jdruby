# Float arrays: dot product.
n = 1_000_000
x = Array.new(n) { |i| i * 0.5 }
y = Array.new(n) { |i| 1.0 / (i + 1) }
d = 0.0
5.times do
  i = 0
  while i < n
    d += x[i] * y[i]
    i += 1
  end
end
p d.round(3)
