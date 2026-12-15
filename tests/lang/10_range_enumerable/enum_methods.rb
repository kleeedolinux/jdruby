def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [[3, 1, 2].sort, %w[pear fig apple].sort_by(&:length), [1, 2, 3, 4].sum { _1 ** 2 }, [[1, 2], [3]].sum([]), %w[a b c].each_with_index.map { |s, i| s * (i + 1) }] }
t { [[1, 2, 3, 4].each_slice(2).to_a, [1, 2, 3].each_cons(2).to_a, [1, 2, 3, 4, 5].chunk_while { |a, b| b == a + 1 }.to_a, [1, 2, 4, 9, 10, 11].slice_when { |a, b| b != a + 1 }.to_a] }
t { [[1, 1, 2, 3, 3].chunk { _1.odd? }.to_a, %w[a b C d].slice_before { _1 =~ /[A-Z]/ }.to_a, [1, 2, 3, 4].slice_after(&:even?).to_a] }
t { [[1, 2, 3].zip([4, 5, 6]), [1, 2].zip([3]), [1, 2, 3].each_entry.to_a, [4, 5].each.with_index(1).to_a, %w[x y z].each.with_object([]).to_a.size] }
t { [[1, 2, 3].inject { |s, x| s + x }, [1, 2, 3].inject(:+), [1, 2, 3].inject(10, :+), [[1, 2], [3, 4]].inject(0) { |s, (a, b)| s + a * b }, [].inject(:+), [].sum] }
t { [%w[a b c d].each_slice(2).map(&:join), (1..4).each_with_index.to_a, [5, 3, 9].each_with_index.max, [5, 3, 9].each_with_index.min_by(&:first), %w[aa b].max_by(&:size)] }
t { [[1, 2, 3, 4].min_by(2) { -_1 }, [1, 2, 3].minmax_by { -_1 }, ["b", "A"].min_by(&:downcase), [1, 2, 3, 4].find_all(&:even?), [1, 2, 3].find_index(3), [1, 2].first(5)] }
t { [[1, 2, 3, 4, 5, 6].group_by { _1 % 3 }, %w[apple avocado banana].group_by { _1[0] }, %w[a b a c a].tally, %w[a b a].tally.sort_by { -_2 }, [1, 2, 3].each_with_object({}) { |x, h| h[x] = x * x }] }
t { [[1, nil, 2].compact, [1, [2, [3]]].flatten, [3, 1, 2].max(2), [1, 2, 3].reverse_each.map { _1 * 2 }, [1, 2, 3].lazy.map { _1 * 2 }.to_a, (1..Float::INFINITY).lazy.select(&:even?).first(3)] }
t { [[1, 2, 3].to_set.class, [[1, :a]].to_h, [1, 2, 3].uniq { _1 % 2 }, [1, 2, 3].zip([4, 5, 6]).map(&:sum), %w[a b].cycle(2).to_a, [1, 2, 3].sum(0.0)] }
