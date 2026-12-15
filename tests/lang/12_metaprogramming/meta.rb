class Model
  def self.field(*names)
    names.each do |n|
      define_method(n) { instance_variable_get("@#{n}") }
      define_method("#{n}=") { |v| instance_variable_set("@#{n}", v) }
      define_method("#{n}?") { !!instance_variable_get("@#{n}") }
    end
    (@fields ||= []).concat(names)
  end
  def self.fields = @fields
  def self.inherited(sub)
    super
    (@subs ||= []) << sub.name
  end
  def self.subs = @subs
  field :id, :title
end
class Post < Model; field :body; end
m = Post.new
m.title = "T"; m.body = "B"
p m.title, m.title?, m.id?, m.body, Model.fields, Post.fields, Model.subs
p m.respond_to?(:body=), Post.instance_methods(false).sort, m.public_send(:title), m.send(:class), m.__send__(:title)
p Post.method_defined?(:id), Post.instance_method(:body).name, m.method(:title).call, m.methods.include?(:title?)
klass = Class.new(Model) do
  field :dyn
  def hi = "hi"
end
Dyn = klass
p klass.name, klass.new.hi, klass.fields, klass.superclass
Post.class_eval do
  def shout = title.upcase
end
p m.shout
m.instance_eval { @title = "changed" }
p m.title, m.instance_variables.sort
Post.send(:define_method, :twice) { |x| x * 2 }
p m.twice(4)
sc = class << m; self; end
p sc == m.singleton_class, sc.instance_methods(false)
m.define_singleton_method(:only_me) { :me }
p m.only_me, m.singleton_methods
p Object.const_get(:Post), Object.const_defined?(:Nope), Model.const_set(:LIMIT, 5), Model::LIMIT, Post.const_get(:LIMIT)
class Model
  def self.const_missing(n) = "missing #{n}"
end
p Model::Whatever
class Tracer
  def self.method_added(n) = (@added ||= []) << n
  def self.added = @added
  def a; end
  def b; end
end
p Tracer.added
p 5.instance_of?(Integer), 5.method(:+).call(3), [1, 2].method(:map).unbind.class, 5.method(:+).owner, :upcase.to_proc.call("a")
um = Array.instance_method(:size)
p um.bind([1, 2, 3]).call, um.bind_call([1])
o = Object.new
o.instance_variable_set(:@a, 1)
p o.instance_variable_defined?(:@a), o.instance_variables, o.remove_instance_variable(:@a), o.instance_variables
p Post.instance_methods(false).include?(:shout), Post.public_method_defined?(:shout), Post.private_method_defined?(:initialize)
Post.send(:remove_method, :shout)
p m.respond_to?(:shout)
class Post; undef_method :twice; end
p m.respond_to?(:twice)
p Kernel.respond_to?(:puts, true), Module === Kernel, Class === Class, Post.instance_of?(Class), main rescue p self.to_s, self.class
p binding.local_variable_get(:m).class, binding.local_variables.include?(:m), eval("1 + 2"), eval("m.title"), binding.eval("klass.name")
x = 10
p eval("x * 2"), instance_eval("self.class"), Post.class_eval("self.name"), Post.instance_eval { self }
p ObjectSpace.respond_to?(:each_object), __method__.inspect, self.inspect, self.class, __FILE__ == $0, __LINE__, __dir__.class
def meth_name = __method__
p meth_name, method(:meth_name).name, method(:meth_name).source_location.class, Comparable.instance_method(:clamp).owner
p Integer.instance_method(:+).arity, Class.instance_method(:new).arity, Post.allocate.class, Post.new.frozen?, Post.name.frozen?
