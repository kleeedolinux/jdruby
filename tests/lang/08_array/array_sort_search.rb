def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [[3, 1, 2].sort, [3, 1, 2].sort { |a, b| b <=> a }, %w[b A c].sort, %w[b A c].sort_by(&:downcase), [[1, "b"], [1, "a"], [0, "z"]].sort, [0.5, 1, -2r].sort] }
t { [[5, 3, 9].max_by { -_1 }, [5, 3, 9].min(2), %w[aa b ccc].max(2) { |a, b| a.size <=> b.size }, [1, 2, 3, 4].sum { _1.odd? ? _1 : 0 }, [[1, 2], [3, 4]].max_by(&:last)] }
t { [[1, 3, 5, 7].bsearch { _1 >= 4 }, [1, 3, 5, 7].bsearch_index { _1 >= 4 }, [1, 3, 5].bsearch { 3 <=> _1 }, [1, 2].bsearch { false }, (1..100).bsearch { _1 * _1 >= 50 }] }
t { [1, "a"].sort }
t { [3, 1].sort_by { nil } }
t { [[1, 2, 3, 4, 5].find_index(3), [1, 2, 3].index { _1 > 1 }, [1, 2, 3, 2].rindex(2), %w[a b c].index("c"), [nil, false].index(false), [].index(1)] }
t { [[1, 2, 3, 4].each_slice(2).map(&:reverse).flatten, [4, 2, 3, 1].sort.reverse!, [1, 2, 3].sort!.equal?(nil), [2, 1].sort!.first, [1, 1, 2].sort.uniq] }
t { a = [5, 1, 4]; [a.sort!, a, a.sort_by! { -_1 }, a, a.reverse!, a.shuffle(random: Random.new(1)).sort == a.sort] }
