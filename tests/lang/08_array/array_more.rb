def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [[1, 2, 3].each_slice(2).to_a, [1, 2, 3, 4].each_cons(3).to_a, [[1, 2], [3, 4]].to_h { |a, b| [b, a] }, [1, 2, 3].zip, [1, 2].product, [1, 2].product([])] }
t { [[3, 5, 2].sort!.first, [1, 2, 3].sum / [1, 2, 3].size.to_f, [1, 2, 3].minmax, [[2, "b"], [1, "a"]].min, %w[bb a ccc].sort_by { [-_1.size, _1] }] }
t { [[nil, 1, false, 2].compact, [1, [2, nil]].flatten.compact, [1, 2, 3].dig(0), [[1, [2]]].dig(0, 1, 0), [1, 2, 3].values_at(0, -1, 5, 1..2)] }
t { a = [1, 2, 3, 4, 5, 6]; [a.select.with_index { |x, i| i.odd? }, a.each_with_index.max_by { |x, i| -i }, a.find_all(&:even?), a.reject(&:even?), a.grep(2..4), a.grep_v(2..4)] }
t { [Array.new(3) { |i| i * i }, Array.new(2, "x"), Array(1..3), [0] * 3, [[0] * 2] * 2, Array.new(2) { [] }.map(&:object_id).uniq.size] }
t { a = [1, 2, 3]; b = a; b << 4; [a, a.equal?(b), a.dup.equal?(a), a.frozen?, a.hash == [1, 2, 3, 4].hash] }
t { [[1, 2, 3].first(2), [1, 2, 3].last(5), [1, 2, 3].sample.class, [1, 2, 3].take(0), [].sum, [].max, [].min_by { _1 }, [1].cycle.first(3)] }
t { [[3, 1, 2].sort.reverse, [3, 1, 2].max(2), [1, 2, 2, 3, 3, 3].tally.max_by(&:last), [1, 2, 3, 4].partition(&:odd?), [[1, :a], [2, :b]].transpose] }
t { [[1, 2] <=> [1, 2], [[1, 2], [1, 1]].sort, [1, "a"] == [1, "a"], [1, [2, [3]]].flatten(1), [1, 2, 3].count(&:odd?), ["a", "b"].each_with_index.to_a.flatten] }
t { [[1, 2, 3].inject(:*), [[1, 2], [3, 4]].sum([]), %w[a b c].each_slice(2).map(&:join), [1, 2, 3].each_cons(2).map { _1 * _2 }, (1..3).flat_map { [_1] * _1 }] }
t { [1, 2, 3].first(-1) }
t { [1, 2] + nil }
t { [[1, 2, 3].pack("C*").bytes, [1, 2].pack("S>*").bytes, ["a", "b"].pack("A3A3"), [3.5].pack("E").unpack1("E"), ["abc"].pack("m").chomp, "YWJj".unpack1("m")] }
