# `module X` inside a block passed to module_eval/class_eval defines X in the block's
# lexical scope (cref), not in the receiver; and it never reopens an X found only in an
# outer lexical scope or an ancestor (activesupport concerning_test, 2 F).
# CRuby 4.0: true / false / true / true / false
module ClassMethods; def outer; end; end
class Base; module CM2; end; end
class Foo < Base
  M = Module.new
  M.module_eval do
    module Inner; end
    module ClassMethods; def mine; end; end
    module CM2; end
  end
  p const_defined?(:Inner, false)
  p M.const_defined?(:Inner, false)
  p Foo::ClassMethods.method_defined?(:mine)
  p Foo::CM2 != Base::CM2
  p Foo::ClassMethods.method_defined?(:outer)
end
