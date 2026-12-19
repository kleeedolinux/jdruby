q = Rational(7, 8)
z = Complex(q, Rational(8, 4))
p [z.numerator.rect, z.denominator, z.numerator / z.denominator == z]
p [(Complex(2, 4) / 2r).rect, (Complex(5, 9) / 2).rect]
p [Complex.polar(2).rect, Complex.rect(Complex(2, 0.0), Complex(3, 0)).rect]
p [Complex(3, 0.0).to_r, Complex(3, 0r).to_f]
class C13Real < Numeric
  def *(v) = 2 * v
  def quo(v) = 9.quo(v)
  def ==(v) = v == 0
end
custom = C13Real.new
p [(Complex(2, custom) * 4).rect, (Complex(3, custom) / 4).rect, Complex(1, custom).to_i]
probe = Object.new
def probe.==(other) = :yes
p [q == probe, q.send(:marshal_dump), q.method(:magnitude) == q.method(:abs)]
begin
  q.truncate(1.0)
rescue => error
  p [error.class, error.message]
end
p [Math.log2(2 ** 4096), Math.asin(Float::NAN).nan?, Math.acos(Float::NAN).nan?]
begin
  Math.log1p(-2)
rescue => error
  p [error.class, error.message]
end
