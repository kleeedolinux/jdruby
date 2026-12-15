def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class Ver
  include Comparable
  attr_reader :parts
  def initialize(s) = @parts = s.split(".").map(&:to_i)
  def <=>(o) = o.is_a?(Ver) ? parts <=> o.parts : nil
  def to_s = parts.join(".")
  def inspect = "v#{self}"
end
t { [Ver.new("1.2") < Ver.new("1.10"), Ver.new("2.0") == Ver.new("2.0"), Ver.new("1.0") > Ver.new("0.9"), Ver.new("1.5").between?(Ver.new("1"), Ver.new("2"))] }
t { [[Ver.new("1.10"), Ver.new("1.2"), Ver.new("1.9")].sort, [Ver.new("3"), Ver.new("1")].max, Ver.new("5").clamp(Ver.new("1"), Ver.new("3")), Ver.new("2").clamp(Ver.new("1")..Ver.new("3"))] }
t { Ver.new("1") < 5 }
t { [Ver.new("1") == 5, Ver.new("1").eql?(Ver.new("1")), Ver.new("1").equal?(Ver.new("1"))] }
t { [5.clamp(1, 3), 5.clamp(..3), 0.clamp(1..), 2.5.clamp(1, 2), "b".clamp("a", "c"), 1.between?(1, 1)] }
t { 5.clamp(3, 1) }
t { [1 <=> 2, "a" <=> "b", [1, 2] <=> [1, 3], nil <=> nil, nil <=> 1, :a <=> :b, 1.0 <=> 0/1r, (1..2) == (1..2)] }
