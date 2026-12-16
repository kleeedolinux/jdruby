# Fixnum arrays: sum by index loop, each and inject.
a = Array.new(1_000_000) { |i| i & 1023 }
s = 0
10.times do
  i = 0
  while i < a.size
    s += a[i]
    i += 1
  end
  a.each { |x| s += x }
  s += a.inject(0) { |m, x| m + x }
end
p s
