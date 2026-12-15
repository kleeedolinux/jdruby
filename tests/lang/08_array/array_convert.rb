def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [[1, [2, [3, [4]]]].flatten, [1, [2, [3, [4]]]].flatten(1), [1, 2, 3].join("-"), [1, [2, [3]]].join(","), [].join, [nil, 1].join("|")] }
t { [[1, 2, 3].inspect, [1, 2, 3].to_s, ["a", :b, nil, 1.5].inspect, [[1, 2], [3, 4]].to_h, [1, 2, 3].to_a.equal?(nil)] }
t { [Array(nil), Array([1]), Array(1..3), Array("a"), Array({a: 1}), Array.new(2), Array.new(2, 0), Array.new(3) { |i| i * i }, Array[1, 2]] }
t { [[1, 2, 3].pack("C*"), [65, 66].pack("U*"), ["abc"].pack("a5").bytes, [1].pack("N").bytes, [1].pack("v").bytes, ["616263"].pack("H*")] }
t { ["ABC".unpack("C*"), "abc".unpack1("H*"), "\x00\x01".unpack("n"), "AB".unpack("a1a1"), [1, 2].pack("s<*").unpack("s<*")] }
t { [[3, 1, 2].sort { |a, b| b <=> a }, %w[b C a].sort_by(&:downcase), [[2, :a], [1, :b]].sort, [0.5, -1, 3].sort, [1, 2, 3].reverse_each.to_a] }
t { [[1, 2, 3].each_slice(2).map(&:sum), [1, 2, 3, 4].each_slice(3).to_a, ["a", "b"].each_with_index.to_a, [1, 2, 3].inject(:+), [1, 2, 3].reduce(10) { |s, x| s * x }] }
t { [[1, 2, 3].first(0), [1, 2, 3] * ",", [1, 2] * 2, [[1, 2], [3, 4]].map { |a, b| a * b }, [[1, [2, 3]]].map { |a, (b, c)| a + b + c }] }
t { [[1, 2, 3].min_by { |x| -x }, [1, 2, 3].sum { 1 }, [1, 2, 3, 4, 5].filter_map { |x| x * 2 if x.even? }, [[1, 2], [1, 3]].uniq(&:first), [1, 2, 3].each_entry.to_a] }
