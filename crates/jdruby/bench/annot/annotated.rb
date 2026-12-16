# cg19: annotations micro-benchmark, annotated half (bench/annot/plain.rb is
# the same code without annotations). Integer and Float kernels behind
# typed signatures, a final method and a never_inline/hot pair.
require "jdruby/annotations"

class K
  extend JDRuby::Annotations

  #: (Integer, Integer) -> Integer
  final def gcd(a, b)
    while b != 0
      t = a % b
      a = b
      b = t
    end
    a
  end

  #: (Float, Float, Integer) -> Float
  def poly(x, k, n)
    s = 0.0
    i = 0
    while i < n
      s = s * x + k
      i += 1
    end
    s
  end

  #: (Integer) -> Integer
  hot def step(i) = (i * 7 + 3) & 1023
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
