def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
Point = Data.define(:x, :y) do
  def +(o) = with(x: x + o.x, y: y + o.y)
  def self.origin = new(0, 0)
end
t { [Point.new(1, 2), Point.new(x: 1, y: 2), Point[3, 4], Point.origin, Point.new(1, 2) + Point.new(3, 4), Point.members] }
t { [Point.new(1, 2) == Point.new(1, 2), Point.new(1, 2).eql?(Point.new(1, 2)), Point.new(1, 2).hash == Point.new(1, 2).hash, Point.new(1, 2).to_h, Point.new(1, 2).frozen?] }
t { Point.new(1) }
t { Point.new(1, 2, 3) }
t { Point.new(x: 1, z: 2) }
t { p1 = Point.new(1, 2); [p1.with(y: 9), p1, p1.inspect, p1.to_s, p1.respond_to?(:x=)] }
case Point.new(1, 2)
in {x:, y:} then p [x, y]
end
case Point.new(5, 6)
in [a, b] then p a + b
end
Empty = Data.define
t { [Empty.new, Empty.new == Empty.new, Empty.members] }
Coord = Data.define(:lat, :lng) do
  def initialize(lat:, lng: 0.0) = super(lat: Float(lat), lng: Float(lng))
end
t { [Coord.new(lat: 1), Coord.new(2, 3), Coord.new(lat: "4.5").lat] }
t { Point.new(1, 2).instance_variable_set(:@x, 5) }
t { [Data.define(:a).new(a: [1]).a.frozen?, Point.ancestors.take(2).last, Point.superclass, Data.respond_to?(:new)] }
