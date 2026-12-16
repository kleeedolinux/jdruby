# Slicing: a[i, n], first(n), drop, dup, to_a, splat.
a = Array.new(1000) { |i| i }
s = 0
def spl(*r) = r.size
200_000.times do |i|
  b = a[i % 500, 400]
  s += b.size + a.first(300).size + a.drop(700).size + a.dup.size + spl(*b)
end
p s
