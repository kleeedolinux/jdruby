# Defining or removing methods on the singleton class of a frozen object raises FrozenError
# (rspec-mocks "Cannot proxy frozen objects"); the singleton class is frozen with it.
S = Struct.new(:foo)
o = S.new(:bar)
o.freeze
p o.singleton_class.frozen?
[
  -> { o.singleton_class.class_exec { define_method(:foo) { :baz } } },
  -> { def o.x = 1 },
  -> { o.singleton_class.send(:alias_method, :foo2, :foo) },
  -> { o.singleton_class.send(:remove_method, :foo) },
  -> { o.extend(Comparable) },
  -> { o.instance_variable_set(:@a, 1) },
].each do |f|
  f.call
  p :no_error
rescue => e
  p [e.class, e.message.sub(/0x\h+/, "XX")]
end
p o.foo
x = Object.new
x.singleton_class # created before freeze
x.freeze
p x.singleton_class.frozen?
begin
  def x.y = 1
rescue => e
  p e.class
end
o2 = S.new(1)
o2.singleton_class.send(:private, :foo)
p S.new(2).foo
begin
  o2.foo
rescue NoMethodError => e
  p e.message.sub(/0x\h+/, "XX")
end
p o2.send(:foo)
