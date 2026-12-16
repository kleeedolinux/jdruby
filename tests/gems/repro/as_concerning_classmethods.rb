# activesupport concerning_test: `module ClassMethods` inside a concerning block belongs to
# the lexical class (Foo), not to the concern. CRuby: true / [:will_be_orphaned]
require "active_support"
require "active_support/core_ext/module/concerning"
class T
  class Foo
    concerning :Bar do
      module ClassMethods
        def will_be_orphaned; end
      end
      const_set :ClassMethods, Module.new { def hacked_on; end }
      class_methods do
        def nicer_dsl; end
      end
    end
  end
end
p T::Foo.const_defined?(:ClassMethods, false)
p T::Foo::ClassMethods.instance_methods
p T::Foo::Bar::ClassMethods.instance_methods.sort
p T::Foo.respond_to?(:will_be_orphaned), T::Foo.respond_to?(:hacked_on)
