# Lexical refinements: activation scope, lookup order, super, send/&:sym.
class RfA
  def foo = "foo"
  def bar = "bar"
end
module RfM
  refine RfA do
    def foo = "refined " + super
    def baz = "baz"
  end
  refine Integer do
    def double = self * 2
  end
end
def before_using(o) = o.foo
p before_using(RfA.new)
p (RfA.new.baz rescue :no_baz)
using RfM
def after_using(o) = o.foo
p before_using(RfA.new), after_using(RfA.new), RfA.new.baz, 3.double
p RfA.new.send(:foo), RfA.new.public_send(:baz), [1, 2].map(&:double)
p RfA.new.respond_to?(:baz)
p RfM.refinements.size, RfM.refinements[0].target
class RfB
  r = Module.new { refine(String) { def shout = upcase + "!" } }
  using r
  p "hi".shout
  def self.call(s) = s.shout
end
p RfB.call("yo")
p ("x".shout rescue :not_here_either) # main has no String refinement
p Module.used_modules
begin
  Module.new { def self.u = using(Module.new) }.u
rescue RuntimeError => e
  p e.message
end
p "#{RfA.new.baz}"
