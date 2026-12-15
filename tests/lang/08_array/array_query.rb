def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [[1, 2, 3].include?(2), [1, 2, 3].index(2), [1, 2, 3, 2].rindex(2), [1, 2, 3].index { |x| x > 1 }, [1, 2, 3].find_index(9)] }
t { [[1, 2, 2, 3].count(2), [1, 2, 3].count(&:odd?), [1, 2].count, [nil, false, 1].compact, [nil, false].any?, [nil, 1].all?, [].all?, [].none?] }
t { [[1, 2, 3].sum, [1.5, 2.5].sum, [[1], [2]].sum([]), ["a", "b"].sum(""), [1, 2, 3].sum { |x| x * 10 }, [0.1] * 10 == [0.1] * 10, ([0.1] * 10).sum] }
t { [[3, 1, 2].max, [3, 1, 2].min, %w[aa b ccc].max_by(&:size), %w[aa b ccc].min_by(&:size), [1, 2, 3, 4].max(2), [1, 2, 3, 4].min(2), [].max] }
t { [[1, 2, 3] <=> [1, 2, 4], [1, 2] <=> [1, 2, 3], [1, 2] == [1, 2], [1, 2].eql?([1.0, 2]), [1, 2] == [1.0, 2], [1, [2]].hash == [1, [2]].hash] }
t { [[1, 2, 3, 4].partition(&:even?), [1, 2, 3, 4].group_by(&:odd?), [1, 2, 3].each_with_object([]) { |x, acc| acc << x * 2 }, %w[a b a].tally] }
t { [[1, 2, 3].bsearch { |x| x >= 2 }, [1, 5, 9].bsearch { |x| 5 <=> x }, [1, 2, 3].sum.fdiv(3), [1, 2, 3, 4].each_cons(2).map(&:sum)] }
t { [[1, 2, 3].cycle.first(7), [1, 2].product([3, 4]), [1, 2, 3].combination(2).to_a, [1, 2, 3].permutation(2).count, [[1, 2], [3, 4]].transpose] }
t { [[1, 2] & [2, 3], [1, 2] | [2, 3], [1, 2, 2] - [2], [1, 2] + [3], [[1, 2], [3]].to_h { |a| [a.first, a.size] }, [1, 2].union([3], [4]), [1, 2, 3].difference([1]), [1, 1, 2].intersection([1])] }
t { [[1, 2, 3].take_while { |x| x < 3 }, [1, 2, 3].drop_while { |x| x < 2 }, [4, 5].each_with_index.map { |x, i| x * i }, [1, 2, 3].zip([4, 5])] }
t { [1, 2, 3].step }
