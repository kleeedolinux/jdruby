# cg19: annotations micro-benchmark, plain half (see annotated.rb).
class K
  def gcd(a, b)
    while b != 0
      t = a % b
      a = b
      b = t
    end
    a
  end

  def poly(x, k, n)
    s = 0.0
    i = 0
    while i < n
      s = s * x + k
      i += 1
    end
    s
  end

  def step(i) = (i * 7 + 3) & 1023
end

k = K.new
acc = 0
f = 0.0
i = 0
while i < 300_000
  acc += k.gcd(i + 17, 1071) + k.step(i)
  f += k.poly(0.5, 1.25, 20) if i % 4 == 0
  i += 1
end
p acc, f.round(6)
