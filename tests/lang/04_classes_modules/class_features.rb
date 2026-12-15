def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class Shape
  attr_reader :name
  @@count = 0
  SIDES = 0
  def initialize(name) = (@name = name; @@count += 1)
  def self.count = @@count
  def to_s = "#{self.class.name}(#{name})"
  def <=>(o) = area <=> o.area
  include Comparable
  def area = 0
end
class Sq < Shape
  SIDES = 4
  def initialize(s) = (super("sq"); @s = s)
  def area = @s * @s
  def sides = SIDES
end
class Circ < Shape
  def initialize(r) = (super("circ"); @r = r)
  def area = (3.14159 * @r * @r).round(2)
end
t { [Sq.new(2).to_s, Circ.new(1).area, Shape.count, Sq.new(3) > Circ.new(1), [Sq.new(1), Circ.new(1)].max.to_s, Sq.new(1).sides, Sq::SIDES, Shape::SIDES] }
t { [Sq.instance_method(:area).owner, Sq.new(2).method(:name).owner, Sq.superclass.superclass, Sq.new(1).is_a?(Comparable), Sq.ancestors.index(Comparable) > Sq.ancestors.index(Shape)] }
class Sq; def area = super + 0; end
t { [Sq.new(3).area, Sq.new(2).frozen?, Sq.new(2).dup.area, Sq.allocate.class, Sq.class_variable_get(:@@count) > 0] }
class Single; class << self; def make = new; attr_accessor :conf; end; end
t { Single.conf = 5; [Single.make.class, Single.conf, Single.singleton_methods.sort] }
class WithEq; attr_reader :v; def initialize(v) = @v = v; def ==(o) = o.is_a?(WithEq) && v == o.v; alias eql? ==; def hash = v.hash; end
t { [WithEq.new(1) == WithEq.new(1), [WithEq.new(1), WithEq.new(1)].uniq.size, {WithEq.new(2) => :x}[WithEq.new(2)], WithEq.new(1).equal?(WithEq.new(1))] }
class ToS; def to_s = "custom"; def inspect = "INS"; end
t { ["#{ToS.new}", ToS.new.to_s, [ToS.new].to_s, ToS.new.inspect, "x" + ToS.new.to_s] }
t { [Class.new(StandardError).new("m").message, Class.new { def hi = 1 }.new.hi, Module.new.class, Struct.new(:a).name] }
