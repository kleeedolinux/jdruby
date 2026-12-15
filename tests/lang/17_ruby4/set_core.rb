def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { s = Set[3, 1, 2]; [s.size, s.include?(2), s.member?(5), s === 1, s.to_a.sort, s.min, s.sort, s.sum, s.frozen?] }
t { a = Set[1, 2, 3]; b = Set[2, 3, 4]; [a | b, a & b, a - b, a ^ b, a + b, a.union(b).size, a.intersection(b), a.difference(b)] }
t { [Set[1, 2] <= Set[1, 2, 3], Set[1, 2].subset?(Set[1]), Set[1, 2, 3].superset?(Set[1]), Set[1, 2] < Set[1, 2], Set[1] == Set[1], Set[1].disjoint?(Set[2]), Set[1, 2].intersect?([2])] }
t { s = Set.new; s << 1 << 1 << 2; s.add(3); [s, s.add?(3), s.add?(4).class, s.delete(1), s.delete?(9), s.length, s.empty?, Set.new.empty?] }
t { [Set.new([1, 2, 3]) { _1 * 10 }, Set[1, 2, 3].map { _1 * 2 }.class, Set[1, 2, 3].select(&:odd?), Set[1, 2, 3].group_by(&:odd?), Set[1, 2].to_set.equal?(nil)] }
t { s = Set[1, 2, 3, 4]; [s.select!(&:even?), s, s.reject! { _1 > 2 }, s, s.delete_if { true }, s.size] }
t { [Set[[1, 2]].to_a, Set["a", "b"].inspect, Set[].inspect, Set[1, Set[2]].inspect, Set[1, 2].to_s, Set[3, 1].sort.first, Set[1, 2].hash == Set[2, 1].hash] }
t { h = {Set[1, 2] => :v}; [h[Set[2, 1]], Set[1, 2].eql?(Set[2, 1]), Set[1, 2].each { }.class, Set[1, 2].each_slice(1).to_a] }
t { [Set[1, 2, 3].partition(&:odd?), Set[1, 2].freeze.frozen?] }
t { Set[1].freeze << 2 }
t { [Set[1, 2, 3].classify(&:odd?), Set[1, 2].filter_map { _1 * 2 if _1 > 1 }, Set[1, 2].minmax, Set[1, 2].count(&:even?), Set.new(1..3).size] }
