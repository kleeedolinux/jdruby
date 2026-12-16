# AR DelegateCache: `def self.open` fires singleton_method_added, and Kernel's module
# functions answer Kernel.respond_to? (so a relation method shadows private Kernel#open)
p Kernel.respond_to?(:open), Kernel.respond_to?(:puts), Kernel.respond_to?(:format), Kernel.respond_to?(:sleep)
p Kernel.respond_to?(:select), Kernel.respond_to?(:test), Kernel.respond_to?(:nope)
class Base
  def self.singleton_method_added(n)
    (@added ||= []) << n
    super
  end
  def self.added = @added
end
class Model < Base
  def self.open = :model_open
  class << self
    def other = 1
  end
end
p Model.added
gen = Module.new
gen.module_eval "def open(...) = :relation_open"
rel = Class.new { include gen }.new
p rel.instance_exec { open }
