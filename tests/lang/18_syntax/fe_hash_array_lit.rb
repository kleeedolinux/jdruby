a = 1
b = 2
h = { a:, b: }
p h
p({ "k": 1 }.keys.first.class, { "k" => 1 }.keys.first.class)
p({ 1 => :one, nil => :nil, [1] => :arr, 1.0 => :float }[1.0])
def kw(**o) = o
p kw(a:, b:), kw("str": 1)
h2 = { **h, c: 3, a: 10 }
p h2
p h.merge(c: 3) { |k, o, n| o + n }, h.to_a, h.min_by { _2 }, h.sum { _2 }
p h.map { |k, v| [k.to_s, v * 2] }.to_h, h.to_h { [_2, _1] }, h.filter_map { _1 if _2 > 1 }
p h.each_with_object({}) { |(k, v), acc| acc[v] = k }
p [1, 2, 3, 4].each_slice(2).to_h { [_1, _2] }
d = Hash.new { |hh, k| hh[k] = k * 2 }
p d[3], d
dd = Hash.new(0)
"hello".each_char { dd[_1] += 1 }
p dd, dd.max_by(&:last), dd.sort_by { -_2 }.first
p [3, 1, 2].sort.reverse, [1, 2, 3].each_cons(2).to_a, [[1, 2], [3]].flatten, [1, [2, [3, [4]]]].flatten(1)
p [1, 2, 3].reduce(:+), [1, 2, 3].inject(10) { _1 + _2 }, %w[a b c].each_with_index.to_a
p [1, 2, 3, 4].group_by(&:odd?), [1, 2, 2, 3].tally, [1, 2, 3].zip([4, 5, 6], [7, 8, 9])
p [nil, 1, false, 2].compact, [3, 1, 2].minmax, [1, 2, 3, 4].take_while { _1 < 3 }, [1, 2, 3].drop(1)
p Array.new(3) { _1 * _1 }, Array.new(2, :x), [0] * 3, [1, 2] * 2, Array(nil), Array([1]), Array(1..3)
arr = [5, 3, 8]
arr.push(1).unshift(0)
p arr, arr.pop, arr.shift, arr, arr.insert(1, :i), arr.delete(:i), arr
p arr.sort!, arr.map!(&:to_s), arr.select! { _1 != "3" }, arr
p [1, 2, 3].sum / [1, 2, 3].size.to_f, [1, 2, 3].each_slice(2).map(&:sum)
p [[1, :a], [2, :b]].each_with_object({}) { |(n, s), h3| h3[s] = n }
p [1, 2, 3].lazy.map { _1 * 2 }.select(&:even?).first(2)
nested = { a: { b: { c: 1 } } }
p nested.dig(:a, :b, :c), nested[:a][:b], nested.fetch(:a).keys
p h.any? { |k, v| v > 1 }, h.all? { _2 > 0 }, h.count, h.find { _2 == 2 }, h.key(2), h.invert
p h.select { _2 > 1 }, h.reject { _2 > 1 }, h.partition { _2 > 1 }, h.sort_by { -_2 }.to_h
p h.transform_values { _1 * 10 }, h.transform_keys(&:to_s), h.group_by { _2.odd? }, h.sum { _2 }
w = %w[apple banana cherry]
p w.map(&:length), w.max_by(&:size), w.sort_by { [-_1.size, _1] }, w.each_with_index.map { "#{_2}:#{_1}" }
p w.join(", "), w.first(2), w.last, w.sample.class, w.include?("banana"), w.index("cherry")
p [1, 2] <=> [1, 2, 3], [1, 2] == [1, 2], [[2, 1], [1, 2]].sort, [0.1, 0.2].sum
p [1, 2, 3].cycle.first(5), [1, 2, 3].each_entry.to_a, (1..10).step(3).to_a, 1.step(10, 4).to_a
ary = [1, 2, 3, 4, 5]
p ary[1..], ary[..1], ary[1...-1], ary[-2..], ary.values_at(0, 2), ary.rotate, ary.each_slice(2).to_a
f, (g, hh), *rest = 1, [2, 3], 4, 5
p f, g, hh, rest
