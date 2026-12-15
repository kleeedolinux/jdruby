def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class Tree
  include Enumerable
  def initialize(*v) = @v = v
  def each(&b) = (@v.each(&b); self)
end
t { t = Tree.new(5, 3, 8, 1); [t.sort, t.min, t.max, t.sum, t.to_a, t.first, t.first(2), t.include?(3), t.count, t.minmax] }
t { t = Tree.new(5, 3, 8, 1); [t.select(&:odd?), t.reject(&:odd?), t.map { _1 * 2 }, t.sort_by { -_1 }, t.group_by(&:odd?), t.partition { _1 > 3 }] }
t { t = Tree.new(5, 3, 8, 1); [t.each_slice(2).to_a, t.each_cons(3).to_a, t.each_with_index.to_a, t.each_with_object([]) { |x, a| a << x }, t.zip(t.to_a)] }
t { t = Tree.new(5, 3, 8, 1); [t.reduce(:+), t.inject { |a, b| a * b }, t.find { _1 > 4 }, t.find_index(8), t.min_by { -_1 }, t.max(2), t.min(2), t.tally] }
t { t = Tree.new(5, 3, 8, 1); [t.lazy.map { _1 + 1 }.to_a, t.each_entry.to_a, t.chunk_while { _2 < _1 }.to_a, t.uniq, t.to_set.size, t.sum { _1 * 1.0 }] }
t { t = Tree.new(5, 3, 8, 1); [t.take(2), t.drop(2), t.take_while { _1 > 2 }, t.drop_while { _1 > 2 }, t.any?(Integer), t.all?(1..8), t.none?(9), t.one?(8)] }
t { t = Tree.new("b", "a"); [t.sort, t.max, t.min_by(&:ord), t.each_slice(1).map(&:first), t.cycle.first(3), t.filter_map { _1.upcase if _1 > "a" }] }
t { t = Tree.new(1, 2, 3); [t.zip([4, 5, 6], [7, 8, 9]), t.flat_map { [_1, -_1] }, t.sum(10), t.to_h { [_1, _1 * _1] }, t.each_entry.next] }
