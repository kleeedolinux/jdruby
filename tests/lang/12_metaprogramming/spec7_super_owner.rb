# define_method(name, Mod.instance_method(name)) onto a class not including Mod:
# super continues from the target class. UnboundMethod#super_method.
module ArrayMixin
  def <<(e)
    super
  end

  def push(*e)
    super
  end
end
a = [1]
ArrayMixin.instance_methods.each do |m|
  a.singleton_class.send(:define_method, m, ArrayMixin.instance_method(m))
end
a << 2
a.push(3)
p a

class SA; def f; :a; end; end
class SB < SA; def f; :b; end; end
class SC < SB; def f; :c; end; end
um = SC.instance_method(:f)
p um.owner
s1 = um.super_method
p s1.class, s1.owner
s2 = s1.super_method
p s2.owner
p s2.super_method
p s2.bind(SC.new).call
p SC.new.method(:f).super_method.super_method.call
p SC.new.method(:f).unbind.super_method.owner
module SM; def g; :m; end; end
class SD; include SM; def g; :d; end; end
p SD.instance_method(:g).super_method.owner
p SM.instance_method(:g).super_method
