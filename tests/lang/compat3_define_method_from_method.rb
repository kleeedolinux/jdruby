# define_method(name, Method) after undef_method restores the method (rspec-mocks restore path)
module M3
  def f(x) = x * 2
  module_function :f
end
sc = M3.singleton_class
orig = M3.method(:f)
sc.send(:undef_method, :f)
p M3.respond_to?(:f)
sc.send(:define_method, :f) { |*| 1 }
p M3.f(5)
sc.send(:undef_method, :f) if sc.method_defined?(:f)
sc.send(:define_method, :f, orig)
p M3.respond_to?(:f), (M3.f(5) rescue $!.class), sc.instance_methods(false)
p sc.public_method_defined?(:f)
