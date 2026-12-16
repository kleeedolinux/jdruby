# alias + redefine + remove_method + re-alias on a singleton class (rspec-mocks stash/restore)
module M3
  def f(x) = x * 2
  module_function :f
end
sc = M3.singleton_class
sc.class_exec do
  alias_method :__f_stash, :f
  define_method(:f) { |*| 1 }
end
p M3.f(5)
sc.class_exec do
  remove_method :f
  alias_method :f, :__f_stash
  remove_method :__f_stash
end
p M3.respond_to?(:f), (M3.f(5) rescue $!.class), sc.instance_methods(false)
class C3; def g = 3; end
o = C3.new
o.singleton_class.class_exec { alias_method :__g, :g; define_method(:g) { 4 } }
p o.g
o.singleton_class.class_exec { remove_method :g; alias_method :g, :__g; remove_method :__g }
p o.g, o.singleton_methods
