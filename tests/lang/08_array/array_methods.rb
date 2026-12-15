a = [5, 3, 8, 1]
p a.sort, a.sort { |x, y| y <=> x }, a.max, a.min, a.sum, a.minmax, a.reverse, a.first, a.last(2), a.take(2), a.drop(2)
p a.map { |x| x * 2 }, a.select(&:even?), a.reject(&:even?), a.find { |x| x > 4 }, a.partition { |x| x > 4 }
p a.include?(3), a.index(8), a.count, a.count(&:odd?), a.each_slice(2).to_a, a.each_cons(2).to_a, a.zip(a.reverse)
p a.inject(:+), a.reduce(1) { |m, x| m * x }, a.group_by(&:odd?), a.sort_by { |x| -x }, a.min_by { |x| (x - 4).abs }
b = a.dup
b << 9; b.push(10, 11); b.unshift(0); b.insert(2, :ins)
p b, b.pop, b.shift, b.delete(:ins), b.delete_at(0), b, b.length
p [1, [2, [3, [4]]]].flatten, [1, [2, [3, [4]]]].flatten(1), [1, nil, 2, nil].compact, [1, 1, 2, 3, 3].uniq, [3, 1, 2].sort!.first
p [1, 2] + [3], [1, 2, 2, 3] - [2], [1, 2] * 2, [1, 2] * ",", [1, 2] & [2, 3], [1, 2] | [2, 3], [[1, 2], [3, 4]].transpose
p a[1..2], a[1, 2], a[-1], a[10], a[1..], a[..1], a.values_at(0, 2, 9), a.fetch(1), a.fetch(9, :d), a.dig(0), a.rotate, a.sample.class
c = Array.new(3) { |i| i * i }
d = Array.new(2, "x")
p c, d, Array(nil), Array([1]), Array(1..3), [0] * 3, %w[a b c], %i[a b], [1, 2, 3].each_with_object([]) { |x, m| m << x * 2 }
p a.join("-"), a.to_a.equal?(a), a.any? { |x| x > 7 }, a.all?(Integer), a.none?(String), a.one? { |x| x == 1 }, [].sum, [].max, [[]].empty?
p a.each_with_index.to_a, a.cycle.first(6), a.combination(2).count, [1, 2, 3].permutation(2).first(3), [1, 2].product([3, 4])
e = [1, 2, 3, 4, 5, 6]
p e.take_while { |x| x < 3 }, e.drop_while { |x| x < 3 }, e.chunk_while { |x, y| y == x + 1 }.to_a, e.slice_when { |x, y| y.odd? }.to_a
p e.each_slice(4).map(&:sum), e.filter_map { |x| x * 2 if x.odd? }, e.flat_map { |x| [x, x] }.first(4), e.tally, %w[a b a].tally
p e.first(0), e.minmax_by { |x| -x }, e.sum { |x| x * 0.5 }, e.find_index(4), e.bsearch { |x| x >= 4 }, e.step rescue p $!.class
f = [3, 1, 2]
f.map! { |x| x + 1 }; f.select! { |x| x > 2 }; f.concat([7, 8]); f.fill(0, 1, 1); f.reverse!
p f, f.clear, f.empty?, [1, 2, 3].delete_if { |x| x == 2 }, [1, 2, 3].keep_if(&:odd?), [nil, 1].compact!, [1].compact!
g, (h, i), *j = 1, [2, 3], 4, 5
p g, h, i, j
first, *mid, last = [1, 2, 3, 4]
p first, mid, last, [1, 2] <=> [1, 3], [1, 2] == [1, 2], [1, 2].eql?([1.0, 2.0]), [1, 2].hash == [1, 2].hash
p [1, 2, 3].inspect, [1, 2, 3].to_s, [[1, 2], [3]].to_h { |x, y| [x, y] }, [1, 2, 3].lazy.map { |x| x * 2 }.select(&:even?).first(2)
p ["b", "a"].sort, ["b", "A", "a"].sort_by(&:downcase), [0.1, 0.2, 0.3].sum, [1, 2.0].sum, ["a", "b"].sum(""), [3, 5].pack("C*")
