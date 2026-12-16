# cg19: final and sealed! used within their rules (no violation): same
# output on CRuby with the shim and on JDRuby. Violations are JDRuby-only
# tests (crates/jdruby/tests/cli.rs annotations_*).
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class Shape
  extend JDRuby::Annotations
  final def kind = "shape"
  def area = 0
end

class Square < Shape
  def initialize(s) = @s = s
  def area = @s * @s # overriding a non-final method is fine
  def to_s = "#{kind} #{area}"
end

puts Square.new(3)

class Point
  extend JDRuby::Annotations
  attr_reader :x, :y
  def initialize(x, y)
    @x = x
    @y = y
  end
  def +(o) = Point.new(x + o.x, y + o.y)
  def to_s = "(#{x}, #{y})"
  sealed!
end

# subclassing in the declaring file is allowed
class Point3 < Point
  def z = 0
end

puts Point.new(1, 2) + Point.new(3, 4)
puts Point3.new(1, 1).z
p Point.instance_method(:+).owner
p [Shape.instance_methods(false).sort, Point.public_instance_methods(false).sort]
