# run from rails/activesupport: probe of test/core_ext/module/concerning_test.rb
ENV["MT_NO_AUTORUN"] = "1"
$LOAD_PATH.unshift "test"
require "./test/core_ext/module/concerning_test"
f = ModuleConcernTest::Foo
p f::ClassMethods, f::ClassMethods.instance_methods
p f.const_defined?(:ClassMethods, false), f::Bar::ClassMethods.instance_methods
p f.singleton_class.ancestors.first(4)
