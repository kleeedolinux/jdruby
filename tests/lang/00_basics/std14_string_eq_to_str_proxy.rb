# String#== with a non-String that responds to to_str (via method_missing proxy)
class Proxy < BasicObject
  def initialize(t) = @t = t
  def method_missing(n, *a, &b) = @t.__send__(n, *a, &b)
  def respond_to_missing?(n, p = false) = @t.respond_to?(n, p)
end
class Plain
  def to_str = "foo"
  def ==(o) = (o == "foo")
end
# ActiveSupport DeprecatedConstantProxy shape: a Module with respond_to? delegated
class ModProxy < Module
  def initialize(t) = @t = t
  instance_methods.each { |m| undef_method m unless /^__|^object_id$/.match?(m) }
  def respond_to?(*a) = @t.respond_to?(*a)
  def method_missing(n, *a, &b) = @t.__send__(n, *a, &b)
end
class RespOnly
  def respond_to?(n, p = false) = n == :to_str || super
  def ==(o) = :called
end
s = "foo"
p s == ModProxy.new("foo")
p s == ModProxy.new("x")
p s == RespOnly.new
p s == Proxy.new("foo")
p s == Proxy.new("bar")
p s == Plain.new
p s.eql?(Plain.new)
p s === Proxy.new("foo")
