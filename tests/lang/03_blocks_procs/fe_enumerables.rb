class Tree
  include Enumerable
  def initialize(*v) = @v = v
  def each(&) = (@v.each(&); self)
end
t = Tree.new(3, 1, 2)
p t.sort, t.map { _1 * 2 }, t.select(&:odd?), t.include?(2), t.min, t.sum, t.to_a, t.first, t.first(2)
p t.sort_by { -_1 }, t.each_slice(2).to_a, t.inject(:+), t.each_with_index.to_a, t.reduce(1) { _1 * _2 }
p t.min_by { _1 }, t.group_by(&:odd?), t.partition(&:even?), t.zip([4, 5, 6]), t.tally, t.count(&:odd?)
p t.each_entry.to_a, t.lazy.map { _1 + 1 }.to_a, t.find_index(2), t.minmax, t.sum { _1 * 10 }, t.uniq
p t.chunk_while { _2 == _1 + 1 }.to_a, t.slice_when { _2 < _1 }.to_a, t.each_cons(2).map(&:sum)
p t.filter_map { _1 * 2 if _1 > 1 }, t.flat_map { [_1, _1] }, t.to_set.size, t.entries
e = [1, 2, 3].each
p e.next, e.next, e.next, (e.next rescue $!.class)
e2 = [1, 2].map
p e2.with_index { |x, i| x * i }, [4, 5].each.with_index(1).to_a
en = Enumerator.new { |y| 3.times { y << _1 } }
p en.to_a, en.next, en.peek, en.size, en.rewind.next
gen = (1..Float::INFINITY).lazy.map { _1 * 2 }.select { _1 % 3 == 0 }
p gen.first(3)
p [1, 2, 3].each_with_object([]).each { |x, acc| acc << x * 2 }
ch = %w[a b c].each_with_index.map { |s, i| s * (i + 1) }
p ch
z = [1, 2, 3].zip([4, 5, 6]).map { |a, b| a * b }.sum
p z
p (1..3).flat_map { [_1] * _1 }, [[1, 2], [3]].sum([]), %w[x y].cycle.take(5)
p [1, 2, 3, 4].each_slice(2).map { |a, b| a + b }, [5, 6].each.with_object(:o).to_a
