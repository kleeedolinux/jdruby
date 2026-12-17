def idx_sum(a)
  s = 0
  i = 0
  n = a.size
  while i < n
    s += a[i]
    i += 1
  end
  s
end
a = Array.new(100_000) { |i| i & 1023 }
x = 0
300.times { x += idx_sum(a) }
p x
