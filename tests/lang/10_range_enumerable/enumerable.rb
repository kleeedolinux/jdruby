class NumList
  include Enumerable
  def initialize(*n) = @n = n
  def each
    return to_enum(:each) { @n.size } unless block_given?
    @n.each { |x| yield x }
    self
  end
end
l = NumList.new(3, 1, 4, 1, 5, 9, 2, 6)
p l.sort, l.map { |x| x * 2 }, l.select(&:even?), l.first, l.first(3), l.min, l.max, l.sum, l.count, l.include?(4), l.to_a
p l.each_slice(3).to_a, l.each_cons(7).to_a, l.reduce(:+), l.inject { |a, b| a * b }, l.sort_by { |x| -x }, l.min_by { |x| -x }, l.minmax
p l.group_by(&:odd?), l.partition { |x| x > 3 }, l.each_with_index.select { |x, i| i.even? }.map(&:first), l.zip(l.map { |x| -x }).first(2)
p l.take_while { |x| x != 5 }, l.drop(6), l.find_index(5), l.uniq, l.tally, l.each_entry.to_a.size, l.lazy.select(&:odd?).map { |x| x * 3 }.first(2)
p l.each.next, l.each.size, l.entries.length, l.chunk_while { |a, b| b > a }.to_a, l.each_with_object([]) { |x, acc| acc.unshift(x) }
p l.find { |x| x > 4 }, l.detect(&:zero?), l.reject(&:odd?), l.flat_map { |x| [x] * 2 }.size, l.sum { |x| x.to_f }, l.to_set.size, l.cycle.first(10).last
p l.min(2), l.max(2), l.max_by(2) { |x| x }, l.none? { |x| x > 9 }, l.all?(Integer), l.any?(9), l.one?(9), l.filter_map { |x| x if x > 5 }
p (1..10).each_slice(3).to_a, (1..Float::INFINITY).lazy.map { |x| x * 2 }.select { |x| x % 3 == 0 }.first(3), (1..3).zip(4..6), (1..4).each_cons(2).to_a
p (1..10) === 5, (1..10).include?(10), (1...10).include?(10), (1..10).sum, (1..10).size, ("a".."e").to_a, (1..10).step(3).to_a, (1.0..2.0).include?(1.5)
p (1..10).min, (1..10).max, (1...10).max, (1..0).to_a, (1..10).first(3), (1..10).last(3), (1..).first(2), (1..10) == (1..10), (1..10).cover?(2..3), (1..3).to_a.reverse
r = (1..10)
p r.begin, r.end, r.exclude_end?, r.minmax, r.count(&:even?), r.select(&:even?), r.each_entry.first, r.inject(:*), r % 3, (r % 3).to_a, r.entries.size
e = [1, 2, 3].each
p e.next, e.next, e.next, (e.next rescue :stop), e.class, [1, 2, 3].each_with_index.to_a, [1, 2, 3].map.with_index(1) { |x, i| x * i }, [4, 5].each.with_index.to_a
fib = Enumerator.new do |y|
  a, b = 0, 1
  loop { y << a; a, b = b, a + b }
end
p fib.take(10), fib.lazy.select(&:even?).first(5), fib.each_with_index.first(2), fib.first(3)
p %w[apple pie a].sort_by { |w| [w.size, w] }, %w[b a].each_with_index.sort.map(&:first), %w[x y].each_with_index.to_h, [1, 2, 3].zip([4, 5, 6], [7, 8, 9])
p [1, 2, 3, 4].sum / 4.0, [[1, :a], [2, :b]].each_with_object({}) { |(n, s), h| h[s] = n }, (1..6).each_slice(2).map(&:sum), (1..3).reduce(10) { |s, x| s - x }
