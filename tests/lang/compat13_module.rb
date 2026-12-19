# Eval inherits the default visibility, but changes apply only to its own code.
mod = Module.new do
  protected
  eval 'def inherited_default = 1'
  eval 'private; def during = 2'
  def after_eval = 3
  eval 'public; def inside = 4'
  def after_public = 5
  public
  eval 'module_function; def singleton_copy = 6'
  def ordinary = 7
end
p mod.public_instance_methods(false).sort
p mod.protected_instance_methods(false).sort
p mod.private_instance_methods(false).sort
p [mod.singleton_copy, mod.respond_to?(:ordinary)]

outer = Module.new
inner = outer.const_set(:Data, Module.new)
leaf = inner.const_set(:Leaf, Module.new)
%w[a b].each do |name|
  outer.set_temporary_name(name)
  p [outer.name, inner.name, leaf.name]
end

module C13Refinements
  Letters = refine(String) { def initials = self[0] }
end
p [C13Refinements::Letters.name, C13Refinements::Letters.to_s]
