require "set"
s = Set[3, 1, 2]
p s.include?(2), s.size, s.to_a.sort
s << 5; s.delete(1)
p s.sort, s.subset?(Set[2, 3, 5, 7]), (s | Set[9]).size, (s & Set[2, 9]).to_a
p s.map { |x| x * 2 }.sort, s.group_by(&:odd?).transform_values(&:sort)
p Set[1, 2] == Set[2, 1], Set[[1, 2]].include?([1, 2]), [1, 1, 2].to_set.size
h = { Set[1] => :a }
p h[Set[1]]
p Set[1, 2].inspect, Set.new([1, 2, 3]) { |x| x * 10 }.sort
p Set[1, 2, 3].partition(&:even?).map(&:sort)
