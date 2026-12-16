# owner / visibility queries of a module_function's singleton copy (rspec-mocks stash check)
module M3
  def f(x) = x * 2
  module_function :f
end
sc = M3.singleton_class
p sc.instance_method(:f).owner == sc
p sc.method_defined?(:f), sc.private_method_defined?(:f), sc.protected_method_defined?(:f)
p M3.method(:f).owner == sc
p sc.instance_method(:f).owner.instance_method(:f).owner == sc
p M3.method(:f).unbind.bind(M3).call(3)
p M3.instance_method(:f).owner, M3.private_method_defined?(:f)
