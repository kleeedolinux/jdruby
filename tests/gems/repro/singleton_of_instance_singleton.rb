# rspec-core example.rb:463 `example_group_instance.singleton_class.hooks`: class methods of
# the object's class must be callable on the singleton class of an instance (its metaclass
# inherits from the class's metaclass). CRuby: [:hooks, :hooks, true]
class G
  def self.hooks = :hooks
end
class H < G; end
o = H.new
p [o.singleton_class.hooks, H.new.singleton_class.superclass.hooks,
   o.singleton_class.singleton_class.superclass == H.singleton_class]
