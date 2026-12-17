# compat11: Enumerator::Lazy multi-value yields, force(*args), drop size, eager
class YM
  include Enumerable
  def each(*a)
    yield
    yield 0
    yield 0, 1
    yield 0, 1, 2
    yield(*a) unless a.empty?
  end
end
y = []
YM.new.to_enum.lazy.map { |v| y << v; v }.force
p y
y = []
p YM.new.to_enum.lazy.select { |v| y << v; true }.force
p y
y = []
YM.new.to_enum.lazy.drop_while { |v| y << v; false }.force
p y
p YM.new.lazy.map { |*a| a }.to_a
p YM.new.lazy.force(:a, :b)
p Enumerator::Lazy.new(Object.new, 100) {}.drop(20).size
p Enumerator::Lazy.new(Object.new, 100) {}.drop(200).size
p Enumerator::Lazy.new(Object.new, 100) {}.drop(20).drop(50).size
p (1..Float::INFINITY).lazy.drop(3).size
seen = []
l = Enumerator::Lazy.new([1, 2, 3]) { |yy, v| seen << v; yy << v }
e = l.eager
p seen, e.class
p e.map { |x| x * 2 }, seen
r = []
YM.new.to_enum.lazy.each { |v| r << v }
p r
r = []
YM.new.to_enum.lazy.each { |*v| r << v }
p r
y = []
p YM.new.to_enum.lazy.flat_map { |v| y << v; [v] }.force
p y
p [1, 2, 3].each.with_index.size, [1, 2].each.each_with_index.size, [1, 2].each.with_object([]).size
p (1..3).lazy.with_index.map { |a, i| a * i }.to_a
