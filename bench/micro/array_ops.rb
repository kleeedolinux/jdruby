a = Array.new(1_000_000) { |i| i }
s = 0
8.times do
  b = a.map { |x| x * 2 }
  c = b.select { |x| x % 3 == 0 }
  s += c.sum + b.length
  d = []
  a.each { |x| d << x if x & 1 == 0 }
  s += d[d.size / 2]
  i = 0
  while i < a.size
    s += a[i]
    i += 1
  end
end
p s
