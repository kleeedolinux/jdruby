# Typed arithmetic kernel, plain form (annotated twin: arith_annot.rb).
class Kernel1
  def mix(a, b) = (a * 31 + b) & 0xffff

  def axpy(x, y) = x * 1.5 + y

  def run(n)
    acc = 0
    f = 0.0
    i = 0
    while i < n
      acc = mix(acc, i)
      f = axpy(f, 0.25) * 0.5
      i += 1
    end
    acc + f.to_i
  end
end

p Kernel1.new.run(20_000_000)
