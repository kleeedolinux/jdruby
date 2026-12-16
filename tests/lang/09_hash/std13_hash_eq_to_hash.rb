# Hash#== / Array#== with a non-Hash/Array that responds to to_hash / to_ary: other == self
class Props
  def initialize(h) = @data = h
  attr_reader :data
  def ==(o) = o.is_a?(Props) ? @data == o.data : @data == o
  def respond_to_missing?(n, p = false) = @data.respond_to?(n, p)
  def method_missing(n, *a, &b) = @data.respond_to?(n) ? @data.public_send(n, *a, &b) : super
end
h = { a: 1 }
p h == Props.new({ a: 1 }), h == Props.new({ a: 2 }), h.eql?(Props.new({ a: 1 }))
p Props.new({ a: 1 }) == Props.new({ a: 1 })
class AryLike
  def to_ary = [1]
  def ==(o) = o == [1]
end
p [1] == AryLike.new, [2] == AryLike.new
p({ a: 1 } == Object.new)
