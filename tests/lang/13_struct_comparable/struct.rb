Point = Struct.new(:x, :y) do
  def dist = Math.sqrt(x * x + y * y)
  def +(o) = Point.new(x + o.x, y + o.y)
end
a = Point.new(3, 4)
b = Point.new(1, 1)
p a, a.dist, a + b, a.to_a, a.to_h, a == Point.new(3, 4), a.eql?(Point.new(3, 4)), a.hash == Point.new(3, 4).hash, a.x, a[1], a[:x], a["y"]
a.x = 10
a[:y] = 20
p a, a.members, Point.members, a.size, a.each.to_a, a.values, a.dig(:x), a.inspect, a.to_s
x, y = *a
p x, y
KW = Struct.new(:a, :b, keyword_init: true)
p KW.new(a: 1, b: 2), KW.new(a: 1).b
P3 = Struct.new(:a, :b)
p P3.new(1), P3.new(a: 1, b: 2), (P3.new(1, 2, 3) rescue $!.message)
D = Data.define(:w, :h) do
  def area = w * h
end
d = D.new(w: 2, h: 3)
p d, d.area, d.with(h: 10), d.to_h, D.new(4, 5), d == D.new(2, 3), d.frozen?, D.members
begin; d.instance_variable_set(:@w, 1); rescue => e; p e.class; end
begin; D.new(1); rescue ArgumentError => e; puts e.message; end
class Ver
  include Comparable
  attr_reader :parts
  def initialize(s) = @parts = s.split(".").map(&:to_i)
  def <=>(o) = parts <=> o.parts
  def to_s = parts.join(".")
end
vs = %w[1.2.3 1.10.0 1.2].map { |s| Ver.new(s) }
puts vs.sort.join(" "), vs.max, vs.min, Ver.new("1.0") == Ver.new("1.0"), Ver.new("2.0").between?(vs.min, vs.max), Ver.new("9").clamp(vs.min, vs.max)
p Ver.new("1") < Ver.new("2"), Ver.new("1") >= Ver.new("2"), (Ver.new("1") < 5 rescue $!.class)
