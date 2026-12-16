# `module X` / `class X` only reopen a constant of the cref itself (or Object at top level),
# never one found lexically or through ancestors
module Mixin
  module ClassMethods; def from_mixin; end; end
end
class Base
  include Mixin
  CM = 1
end
class Outer < Base
  module ClassMethods; def a; end; end
  class Foo
    module ClassMethods
      def b; end
    end
  end
  module Mixin; def own; end; end
end
p Outer::Foo::ClassMethods.instance_methods, Outer::ClassMethods.instance_methods
p Mixin::ClassMethods.instance_methods
p Outer::Mixin.instance_methods, ::Mixin.instance_methods
class Outer
  class Foo
    M = Module.new
    M.module_eval do
      module ClassMethods; def c; end; end
    end
  end
end
p Outer::Foo::ClassMethods.instance_methods.sort
class Sub < Base
  M = Module.new
  M.module_eval do
    module ClassMethods; def d; end; end
  end
end
p Sub.const_defined?(:ClassMethods, false), Mixin::ClassMethods.instance_methods
# a class's own constant wins over a prepended module's (concerning prepend: true)
module Pre; X = :pre; Y = :pre_y; end
class WithPre
  X = :own
  prepend Pre
  def x = [X, Y]
end
p WithPre::X, WithPre::Y, WithPre.const_get(:X), WithPre.new.x
class WithPreSub < WithPre; end
p WithPreSub::X, WithPreSub.const_get(:Y)
