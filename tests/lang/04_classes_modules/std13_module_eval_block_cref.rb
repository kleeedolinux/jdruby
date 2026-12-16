# module_eval/class_eval with a block: `module X`/`class X`/`X = 1` stay in the lexical scope,
# methods go to the receiver (ActiveSupport concerning_test)
class Foo
  M = Module.new
  M.module_eval do
    module Inner
      def self.hi = :hi
    end
    class InnerC; end
    K = 1
    def meth = :m
  end
end
p Foo.const_defined?(:Inner, false), Foo::M.const_defined?(:Inner, false)
p Foo.const_defined?(:InnerC, false), Foo.const_defined?(:K, false)
p Foo::M.instance_methods
Foo::M.module_eval("module StrInner; end")
p Foo::M.const_defined?(:StrInner, false)

# ActiveSupport Module#concerning: Module.new { module_eval(&block) }
class Module
  def my_concerning(name, &block)
    const_set name, Module.new { module_eval(&block) }
  end
end
class Bar
  my_concerning :Baz do
    module ClassMethods
      def orphan; end
    end
    const_set :ClassMethods, Module.new { def hacked; end }
    mod = const_defined?(:ClassMethods, false) ? const_get(:ClassMethods) : const_set(:ClassMethods, Module.new)
    mod.module_eval { def nicer; end }
  end
end
p Bar.const_defined?(:ClassMethods, false)
p((Bar::ClassMethods.instance_methods rescue $!.class))
p Bar::Baz::ClassMethods.instance_methods.sort
