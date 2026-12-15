def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
S = Struct.new(:a, :b)
t { [S.new(1, 2), S.new(1), S.new(1, 2).to_a, S.new(1, 2).to_h, S.members, S.new(1, 2) == S.new(1, 2), S.new(1, 2).eql?(S.new(1, 2.0))] }
t { S.new(1, 2, 3) }
t { s = S.new(1, 2); s.a = 10; s[:b] = 20; [s, s[0], s["a"], s[-1], s.values, s.size, s.each.to_a, s.each_pair.to_a] }
t { S.new(1, 2)[5] }
t { S.new(1, 2)[:zz] }
K = Struct.new(:x, :y, keyword_init: true)
t { [K.new(x: 1, y: 2), K.new(x: 1).y, K.keyword_init?, K.members] }
P = Struct.new(:x, :y) do
  def dist = Math.sqrt(x * x + y * y)
  def to_s = "(#{x},#{y})"
end
t { [P.new(3, 4).dist, P.new(1, 2).to_s, "#{P.new(1, 2)}", P.new(1, 2).inspect, P.ancestors.include?(Enumerable), P.new(5, 1).max, P.new(1, 2).sum] }
Struct.new("Named", :q)
t { [Struct::Named.new(1), Struct::Named.new(1).inspect] }
t { [S.new(1, [2]).dig(:b, 0), S.new(1, 2).values_at(0, 1), S.new(1, 2).deconstruct, S.new(1, 2).deconstruct_keys([:a]), S.new(3, 4).to_h { |k, v| [k.to_s, v * 2] }] }
t { s = S.new(1, 2).freeze; s.a = 5 }
t { [S.new(1, 2).hash == S.new(1, 2).hash, {S.new(1, 2) => :v}[S.new(1, 2)], S.new(nil, nil).to_a, S.superclass, Struct.new(:a).new(1).frozen?] }
