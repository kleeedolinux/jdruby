# jdruby: typed
# cg19: annotations v0 (docs/annotations.md). Same output on CRuby (with the
# no-op shim) and on JDRuby (entry checks, hints, final/sealed! checks).
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class Calc
  extend JDRuby::Annotations

  #: (Integer, Integer) -> Integer
  def add(a, b) = a + b

  #: (Float, Float?) -> Float
  def scale(x, k = nil) = x * (k || 2.0)

  #: (String, ?Integer) -> String
  def rep(s, n = 2) = s * n

  #: (Array, untyped) -> Integer
  def count(a, x) = a.count(x)

  # @rbs is not checked in v0; a plain comment between keeps no signature
  #: (Integer) -> Integer
  # (comment)
  def loose(x) = x.to_s

  #: (Integer, Integer) -> Integer
  never_inline def mul(a, b) = a * b

  #: (Integer) -> Integer
  hot def sq(x) = x * x

  cold def rare(x) = x
  inline def tiny(x) = x + 1
  aot def built(x) = x - 1
end

c = Calc.new
p c.add(2, 3), c.add(2**70, 1)
p c.scale(1.5), c.scale(1.5, nil), c.scale(1.5, 4.0)
p c.rep("ab"), c.rep("x", 3)
p c.count([1, 2, 1], 1), c.count([], nil)
p c.loose("not an integer")
p c.mul(6, 7), (1..5).map { |i| c.sq(i) }.sum
p c.rare(:r), c.tiny(1), c.built(1)

# a hot loop over a typed method: tiers up the same on every implementation
s = 0
i = 0
while i < 20_000
  s = c.add(s, i % 7)
  i += 1
end
p s

# hint and final calls return the method name, like `private def`
class Names
  extend JDRuby::Annotations
  p(never_inline(def a = 1))
  p(final(def b = 2))
  p(final(:a, :b))
end
p Names.new.a + Names.new.b
