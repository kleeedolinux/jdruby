p 1.0, 1.5, 100.0, 1e100, 1.0e-10, 123456789.123456789, 1e15, 1e16, -0.0
p :a, :"with space", :"9x", :+, :[], :a?, :b!, :c=, :"=", :A
p "a\tb\n", 'sq', "\e", "あ", "#{1}", "#x", "\#{x}"
p [], {}, [nil, true], {1 => 2}, {a: 1}, {"a b": 1}, {:"a-b" => 1, nil => 2}
p 1..2, 1...2, (1..), (..5), "a".."c"
p nil.to_s, nil.to_a, nil.inspect, true & false, true ^ true, nil.to_i
p Object, Comparable, Integer.class, Class.class, nil.class, 1.class, 1.0.class, (2**70).class
puts [1, "a", :b, nil, 2.0].to_s, {a: {b: [1]}}.to_s, :sym.inspect, "str".to_s
p Struct.new(:a, :b).new(1, 2)
S = Struct.new(:x, :y)
p S.new(1, "2"), S.new(1), 1.then { _1 + 1 }
