# cpx4: Symbol#== fast path and its redefinition / prepend / refinement
def eq(a, b) = a == b
r = []
3.times { r << eq(:a, :a) << eq(:a, :b) << eq(:a, "a") << eq(:a, nil) << (:x == :"x") }
r << [:a, :b, :a].count(:a) << [:a, :b].include?(:b)
module Loud
  def ==(o) = o.to_s == to_s
end
Symbol.prepend(Loud)
r << eq(:a, "a") << eq(:a, :a) << eq(:a, :b)
p r
class Symbol
  def ==(o) = :always
end
p [eq(:a, :b), :q == 1]
