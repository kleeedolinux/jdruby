# jdruby: typed
# Float kernel (Horner polynomial + accumulate), annotated form
# (plain twin: float_plain.rb).
#: (Float, Float, Float, Float) -> Float
def poly(x, a, b, c) = ((a * x + b) * x + c) * x

def bench(n)
  s = 0.0
  i = 0
  x = 0.5
  while i < n
    s += poly(x, 1.5, -0.25, 0.125)
    x += 0.000001
    i += 1
  end
  s
end

p bench(10_000_000).round(3)
