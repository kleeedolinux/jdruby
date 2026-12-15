def each_n(n)
  i = 0
  while i < n
    yield i
    i += 1
  end
end
s = 0
each_n(30_000_000) { |x| s += x & 15 }
t = 0
3_000_000.times { |x| t += x }
[1, 2, 3, 4, 5, 6, 7, 8].each { |v| 500_000.times { t += v } }
p s, t
