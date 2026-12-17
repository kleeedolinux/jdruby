a = Array.new(1_000_000) { |i| (i * 7919) & 0xfffff }
s = 0
50.times { s += a.max - a.min }
p s
