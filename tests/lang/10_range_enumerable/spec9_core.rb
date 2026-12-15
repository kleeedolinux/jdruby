# spec9: core semantics fixed in round 15
# Range: allocate + initialize, subclasses, each stops without #succ on the end
r = Range.allocate
r.send(:initialize, 1, 3, true)
p r, r.frozen?, Range.private_instance_methods(false).include?(:initialize)
begin; (0..1).send(:initialize, 1, 2); rescue FrozenError => e; p e.class; end
rc = Class.new(Range) { def initialize(a, b) = super(a, b + 1) }
x = rc.new(1, 2)
p x.class == rc, x.to_a, x.frozen?
p (1..3).reverse_each.size, (..3).reverse_each.size, (1..5).reverse_each.first(2)
p((..5).max(2), (...5).max(2), (1..).min(2), ("a"..."c").max)
begin; (..5).max { 1 }; rescue RangeError => e; p e.message; end
class Succ
  attr_reader :v
  def initialize(v) = @v = v
  def succ = (raise "succ on end" if v >= 3; Succ.new(v + 1))
  def <=>(o) = v <=> o.v
end
p (Succ.new(1)..Succ.new(3)).map(&:v)

# Enumerable: cycle, multiple yields, minmax in one pass, find_index enum size
p [1, 2].cycle(2).to_a, [1, 2].cycle.size, [].cycle.size, [1].cycle(-1) { }
y = Object.new
def y.each = (yield 1, 2; yield 3, 4)
y.extend(Enumerable)
p y.all? { |a| a.is_a?(Integer) }, y.any? { |*a| a == [3, 4] }, y.find_index { |a, b| b == 4 }
begin; [1].all?(1, 2); rescue ArgumentError => e; p e.message; end
p [3, 1, 2].each_slice(1).minmax { |a, b| a <=> b }, [1, 2].find_index.size

# Numeric#remainder coerces a non-Numeric; Array#* tries #to_str
sep = Object.new
def sep.to_str = "-"
p [1, 2, 3] * sep, [1, 2] * 2
s = +"ab"
s.concat(s, s)
p s
a = "".encode("US-ASCII")
a << 200
p a.encoding
# Array#[] with an ArithmeticSequence
arr = [0, 1, 2, 3, 4, 5]
p arr[(0..).step(2)], arr[(..3).step(-1)], arr[(1...5) % 3], arr[(5..0).step(-2)]
begin; arr[(0..10) % 2]; rescue RangeError => e; p e.message; end
# Kernel#raise cause: checks
begin; raise "x", cause: 1; rescue TypeError => e; p e.message; end
e1 = RuntimeError.new("a")
begin; raise e1, cause: e1; rescue => e; p e.cause; end
# Method#inspect with aliases
class AliasM; def orig = 1; alias renamed orig; end
p AliasM.new.method(:renamed).inspect.include?("renamed(orig)")
p String.method(:include).inspect.start_with?("#<Method: #<Class:String>(Module)#include")
# instance_eval with a block and arguments
begin; Object.new.instance_eval(1) { }; rescue ArgumentError => e; p e.message; end
begin; Module.new.prepend; rescue ArgumentError => e; p e.message; end
