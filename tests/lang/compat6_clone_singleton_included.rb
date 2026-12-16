# Object#clone copies the singleton class with the modules it includes/prepends and its
# ivars (rspec-expectations DSL matchers: `class << self; include(@defs = Module.new); end`).
class M
  def initialize
    klass = class << self
      include(@user_defs = Module.new)
      self
    end
    klass.instance_variable_get(:@user_defs).send(:define_method, :matches?) { |x| x == 1 }
  end
end
m = M.new
p m.matches?(1)
c = m.clone
p c.matches?(1)
p c.singleton_class.include?(m.singleton_class.instance_variable_get(:@user_defs))
p c.singleton_class.instance_variable_get(:@user_defs).equal?(m.singleton_class.instance_variable_get(:@user_defs))
d = m.dup
p d.respond_to?(:matches?)

# a singleton method that calls super into a module included in the singleton class
class M
  def add_override
    singleton_class.send(:define_method, :matches?) { |x| [:override, super(x)] }
  end
end
m.add_override
p m.matches?(1)
c2 = m.clone
p c2.matches?(1)
p c2.method(:matches?).owner == c2.singleton_class

o = Object.new
o.extend(Comparable)
o.singleton_class.prepend(Module.new { def hi = :pre })
def o.hi = :own
def o.own = :own2
oc = o.clone
p oc.hi, oc.own, oc.singleton_class.include?(Comparable)
p oc.is_a?(Comparable)
f = o.clone(freeze: true)
p f.frozen?, f.hi
