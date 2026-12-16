# Alias entries keep the method body they were made from: re-aliasing a stash and removing
# the stash restores the original (rspec-mocks any_instance reset of an aliased method).
class P
  def m = 1
  alias_method :a, :m
  def caller_of_a = a
end
P.class_eval do
  alias_method :__a_stash, :a
  define_method(:a) { 2 }
end
p P.new.caller_of_a
P.class_eval do
  remove_method :a
  alias_method :a, :__a_stash
  remove_method :__a_stash
end
p P.new.caller_of_a
p P.instance_method(:a).name, P.instance_method(:a).original_name
p P.public_method_defined?(:__a_stash)
class Q < P
  alias_method :b, :a
end
P.send(:remove_method, :a)
p Q.new.b
p P.new.respond_to?(:a)
