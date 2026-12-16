# jdruby: typed
# cg21: loop-free methods with checked Integer/Float parameters get typed
# versions of their body (raw doubles, no Fixnum tag tests). Every edge
# case must still give CRuby's answer: Integer overflow to Bignum, Bignum
# arguments, heap Floats, NaN/-0.0, Integer*Float mixing, redefinition of
# an operator after the methods were compiled.
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

#: (Float, Float, Float) -> Float
def horner(x, a, b) = (a * x + b) * x - a / x

#: (Integer, Integer) -> Integer
def imix(a, b) = (a * b + a - b) * 3

#: (Integer, Float) -> Float
def mixed(i, f) = i * f + i - f / 2

def run
  s = 0.0
  t = 0
  m = 0.0
  i = 0
  while i < 3000
    x = 0.5 + i * 0.001
    s += horner(x, 1.5, -0.25)
    t += imix(i, i + 7)
    m += mixed(i, x)
    i += 1
  end
  [s.round(6), t, m.round(6)]
end

3.times { p run }
p horner(1e300, 2.0, 1.0), horner(-0.0, 1.0, 0.0), horner(Float::NAN, 1.0, 1.0).nan?
p imix(2**62, 3), imix(-(2**62), 2**62), imix(2**80, 1), imix(4611686018427387903, 4611686018427387903)
p mixed(2**70, 0.5), mixed(-3, 1e308)
class Integer
  alias_method :cg21_old_plus, :+
  def +(o) = cg21_old_plus(o).cg21_old_plus(1000)
end
p imix(2, 3)
class Integer
  alias_method :+, :cg21_old_plus
end
p imix(2, 3)
