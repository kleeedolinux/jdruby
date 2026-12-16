def f(n)
  s = 0
  i = 0
  while i < n
    s = s + i * 2 - 1
    i = i + 1
  end
  s
end

def g(a, b)
  a + b
end

def h(x)
  x < 10 ? x * 3 : x - 1
end

r = 0
200.times { r += f(1000) }
p r
# polymorphic: Integer then Float then String, plus overflow to Bignum
50.times { g(1, 2) }
p g(1.5, 2), g("a", "b"), g(2**62, 2**62)
100.times { |i| h(i) }
p h(2.5), h(4), h(2**64)
p (1..40).map { |i| g(i, i) }.sum
