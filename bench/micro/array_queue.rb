# Queue pattern: push + shift, 10M operations on a short queue and a long one.
q = []
s = 0
5_000_000.times { |i| q.push(i); s += q.shift }
long = Array.new(100_000) { |i| i }
2_500_000.times { |i| long.push(i); s += long.shift }
p s, q.size, long.size
