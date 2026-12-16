# Rational#** (rational.c nurat_expt): coerce, zero with negative exponents,
# integral Rational exponents, Float exponents
p Rational(3, 4) ** 2
p Rational(3, 4) ** -2
p Rational(3, 4) ** Rational(2, 1)
p Rational(9, 4) ** Rational(1, 2)
p Rational(9, 4) ** 0.5
p Rational(1, 1) ** (2**70)
p Rational(-1, 1) ** (2**70 + 1)
p Rational(0, 1) ** (2**70)
[-> { Rational(0, 1) ** -1 }, -> { Rational(0, 1) ** Rational(-1, 1) },
 -> { Rational(0, 1) ** Rational(-1, 2) }, -> { Rational(0, 1) ** -(2**70) }].each do |f|
  begin
    p f.call
  rescue ZeroDivisionError => e
    p e.message
  end
end
p Rational(0, 1) ** -1.0
begin
  Rational(3, 2) ** (2**70)
rescue ArgumentError => e
  p e.message
end
c = Rational(-8, 1) ** Rational(1, 3)
p c.class, c.real.round(6), c.imaginary.round(6)
c = Rational(-1, 4) ** 0.5
p c.class, c.real.round(6), c.imaginary.round(6)
p Rational(-1, 4) ** 2.0
o = Object.new
def o.coerce(x) = [x, 2]
p Rational(3, 4) ** o
begin
  Rational(1, 2) ** "x"
rescue TypeError => e
  p e.message
end
