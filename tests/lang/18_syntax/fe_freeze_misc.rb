o = Object.new
class << o
  def to_s = "custom"
end
p "#{o}", o.to_s
p 5.frozen?, "lit".dup.frozen?, [].frozen?, :s.to_proc.frozen?
a = [1, 2].freeze
begin
  a << 3
rescue FrozenError => e
  p e.class, e.message
end
h = { a: 1 }.freeze
p h.frozen?, h.merge(b: 2).frozen?
d = "abc".freeze
p d.upcase, d.frozen?, d.equal?(d.freeze)
p ObjectSpace.respond_to?(:each_object), GC.respond_to?(:start)
p Comparable.instance_method(:between?).owner, Kernel.method(:puts).arity
p 1.then { _1 + 1 }, 1.tap { |x| x + 100 }, [1].tap { _1 << 2 }
p Object.new.then { _1.class }
x = 5.itself
p x, [1, 2, 2].uniq.itself, nil.to_h, [[1, 2]].to_h
p 10.then { |v| v > 5 ? :large : :small }
cls = Class.new do
  attr_writer :w
  def initialize = @w = 0
  def w_val = @w
end
c = cls.new
c.w = 4
p c.w_val
p c.instance_variable_get(:@w), c.frozen?, c.dup.w_val, c.clone(freeze: true).frozen?
s = Object.new
def s.==(o) = true
p s == 1, s != 1, s.eql?(1)
p(([1, 2] in [Integer, Integer]))

