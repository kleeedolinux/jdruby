def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
P = Struct.new(:x, :y, keyword_init: true)
t { [P.new(x: 1, y: 2), P.new(x: 1), P.members, P.keyword_init?, P.new(x: 1, y: 2).to_h] }
t { P.new(1, 2) }
t { P.new(z: 1) }
Q = Struct.new(:a, :b)
t { [Q.new(a: 1, b: 2), Q.new({a: 1}), Q.new(1, b: 2), Q.keyword_init?] }
R = Struct.new(:a) do
  include Comparable
  def <=>(o) = a <=> o.a
end
t { [R.new(1) < R.new(2), [R.new(3), R.new(1)].sort.map(&:a), R.new(2).clamp(R.new(1), R.new(3)).a, R.new(5).between?(R.new(1), R.new(9))] }
t { s = Q.new(1, 2); a, b = *s; [a, b, s.to_a.sum, s.select(&:odd?), s.each_with_index.to_a, s.filter_map { _1 * 2 if _1 > 1 }] }
t { [Q.new(1, 2).inspect, Q.new("s", nil).to_s, Q.new([1], {k: 2}).inspect, Struct.new(:z).new(1).inspect] }
