class C13Input
  attr_accessor :allow
  attr_reader :calls
  def initialize(allow)
    @allow = allow
    @calls = []
  end
  def respond_to?(name, priv = false)
    @calls << [name, priv]
    allow
  end
  def to_ary = [1, 2]
  def to_a = [3, 4]
  def respond_to_missing?(name, priv)
    @calls << [:missing, name, priv]
    true
  end
end
[false, true].each do |allow|
  obj = C13Input.new(allow)
  a, b = obj
  p [a.equal?(obj), b]
  p [*obj].map { |v| v.equal?(obj) ? :obj : v }
  p defined?(obj.some_method)
  p obj.calls
end

delegate = BasicObject.new
def delegate.method_missing(name, *)
  return [:a, :b] if name == :to_ary
  super
end
p [1].product(delegate)
p [delegate].flatten
def delegate.respond_to?(name, *) = false
p [delegate].flatten.first.equal?(delegate)

class C13Short
  def respond_to?(name) = true
  def respond_to_missing?(name, priv) = true
end
p defined?(C13Short.new.unknown)
