class P1
  def initialize(a, k: 1, j: 2) = @v = [a, k, j]
  attr_reader :v
end
class P2
  def initialize(*a, **o) = @v = [a, o]
  attr_reader :v
end
class P3
  def initialize(h) = @v = h
  attr_reader :v
end
class P4; end
class P5
  def self.new(*a, **o) = [:own, a, o]
end
class P6 < P1
  def initialize(a, k: 0) = super
end
p P1.new(1, k: 2).v, P1.new(1, j: 3, k: 4).v, P1.new(1).v
p P2.new(1, k: 2).v, P2.new(k: 2).v
p P3.new(k: 2).v, P5.new(1, k: 2), P6.new(1, k: 5).v
h = { k: 8 }
p P1.new(1, **h).v, P2.new(**{}).v, P1.new(1, **h).v.equal?(nil)
begin
  P1.new(1, z: 2)
rescue ArgumentError => e
  p e.message
end
begin
  P4.new(k: 1)
rescue ArgumentError => e
  p e.message
end
p P4.new(**{}).class
S = Struct.new(:a, :b, keyword_init: true)
p S.new(a: 1, b: 2)
T = Struct.new(:a, :b)
p T.new(a: 1, b: 2), T.new(1, 2)
D = Data.define(:x, :y)
p D.new(x: 1, y: 2), D.new(1, 2)
p String.new("ab", capacity: 10), Hash.new(capacity: 4), Array.new(2) { _1 }
p((Class.new { def initialize(k:) = @k = k; attr_reader :k }).new(k: 3).k)
p P1.send(:new, 1, k: 9).v, P1.method(:new).call(2, k: 1).v
e = RuntimeError.new("m")
p e.message
p ArgumentError.new("x").message
require "set"
p Set.new([1, 2]).size
p Thread.new(1) { |x| x + 1 }.value
o = Object.new
def o.initialize(**k) = k
p P2.new(1, 2, k: 1, **{ j: 2 }).v
