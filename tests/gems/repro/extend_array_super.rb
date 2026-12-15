# bootsnap ChangeObserver.register: methods of a (not included) module copied onto an
# Array's singleton class with define_method(name, Mod.instance_method(name)); `super` in
# them must continue from the singleton class (Array#<<).
# CRuby: [1, 2, 3, 4] / ok
module ArrayMixin
  def <<(e)
    super
  end

  def push(*e)
    super
  end
  [:shift].each do |m|
    define_method(m) do |*a, &b|
      super(*a, &b)
    end
  end
end
a = [1]
ArrayMixin.instance_methods.each do |m|
  a.singleton_class.send(:define_method, m, ArrayMixin.instance_method(m))
end
a << 2
a.push(3)
a.unshift(0)
a.shift
a << 4
p a
puts "ok"
