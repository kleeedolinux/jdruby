# Typed block versions: loops whose operators are speculated Float/Integer,
# and the cases where the speculation must fail and fall back.

def fsum(a, b, n)
  i = 0
  s = 0.0
  while i < n
    s = s + a * b - 0.5
    i += 1
  end
  s
end
p fsum(1.5, 2.0, 10)
# speculation on Float fails: Integer arguments, Rational, mixed
p fsum(3, 4, 10)
p fsum(Rational(1, 3), 3, 4)
p fsum(2, 0.25, 3)

# integer overflow in a Fixnum-speculated loop
def grow(x, n)
  i = 0
  while i < n
    x = x * 3 + 1
    i += 1
  end
  x
end
p grow(1, 50)
p grow(1.0, 5)

# division / modulo semantics on the fast path
def divs(n)
  r = []
  i = -n
  while i <= n
    r << (i / 3) << (i % 3) << (i / -3) << (i % -3)
    i += 1
  end
  r
end
p divs(4)
def zero(n)
  i = 0
  while i < n
    i += 1
    x = 10 / (i - i)
  end
rescue ZeroDivisionError => e
  [i, e.class]
end
p zero(3)

# Float values held unboxed must be boxed when they escape
class Acc
  attr_accessor :v
  def initialize = @v = 0.0
end
def esc(n)
  a = Acc.new
  arr = []
  i = 0
  x = 0.1
  while i < n
    x = x * 1.5
    a.v = x
    arr << x
    i += 1
  end
  [a.v, arr.size, arr.last, x]
end
p esc(20)

# exceptions while doubles are unboxed: rescue sees the right locals
def raiser(n)
  x = 1.25
  i = 0
  begin
    while i < n
      x = x * 2.0
      i += 1
      raise "stop" if i == 3
    end
  rescue => e
    return [x, i, e.message]
  end
  x
end
p raiser(10)

# huge / tiny doubles outside the flonum range
def extreme(x, n)
  i = 0
  while i < n
    x = x * 1e100
    i += 1
  end
  x
end
p extreme(1.0, 5), extreme(1.0e-300, 2), extreme(-0.0, 2)

# comparisons and NaN
def cmp(a, b)
  i = 0
  r = []
  while i < 2
    r << (a < b) << (a <= b) << (a > b) << (a >= b)
    a += 0.5
    i += 1
  end
  r
end
p cmp(1.0, 1.25), cmp(Float::NAN, 1.0)

# Math.sqrt inlined, and redefined later
def roots(n)
  i = 0
  s = 0.0
  while i < n
    s += Math.sqrt(i.to_f)
    i += 1
  end
  s
end
p roots(10)
p((Math.sqrt(-1.0) rescue $!.class))
p Math.sqrt(16), Math.sqrt(2.0)
