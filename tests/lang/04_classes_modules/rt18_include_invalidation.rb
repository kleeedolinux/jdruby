# include/extend/prepend after call sites ran (and may be compiled): only the
# names the inserted modules define change resolution; everything else keeps
# working (per-name invalidation, runtime class.rs hier_changed_for).
class Pt
  def initialize(x) = (@x = x)
  def x = @x
  def method_missing(n, *a) = n == :y ? -1 : super
  def respond_to_missing?(n, p = false) = n == :y || super
end
def run(o) = (1..300).sum { o.x + o.y }
pt = Pt.new(2)
p run(pt)
module Unrelated; def zzz = 0; end
Pt.include(Unrelated)
p run(pt)
module HasY; def y = 10; end
Pt.include(HasY)
p run(pt)
module Pre; def x = 100; end
Pt.prepend(Pre)
p run(pt)
o = Pt.new(1)
module Ext; def y = 1000; end
o.extend(Ext)
p run(o), run(pt)
module Neg; def ! = :neg; end
class Object; include Neg; end
p(!pt)
p [1, 2].map { |v| !v }
