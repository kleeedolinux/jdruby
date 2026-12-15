def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { h = {a: 1, b: 2}; r = []; h.each { |k, v| r << [k, v] }; h.each_pair { |pair| r << pair }; r }
t { h = {a: 1, b: 2}; r = []; h.each_key { |k| r << k }; h.each_value { |v| r << v }; h.each_with_index { |(k, v), i| r << i }; r }
t { h = {a: 1, b: 2}; [h.each.next, h.map { |pair| pair.class }, h.map { |k| k.class }, h.each_entry.to_a] }
t { h = {a: 1, b: 2}; [h.inspect, h.to_s, {1 => "x", nil => [1], "s" => :t}.inspect, {"a b": 1}.inspect, {:+ => 1, :a? => 2, :b! => 3, :c= => 4}.inspect] }
t { [{a: 1} == {a: 1.0}, {a: 1}.eql?({a: 1}), {a: 1, b: 2} == {b: 2, a: 1}, {a: 1}.hash == {a: 1}.hash, {a: 1} <= {a: 1, b: 2}, {a: 1} > {}] }
t { [Hash[[[1, 2]]], Hash[1, 2, 3, 4], [[1, 2]].to_h, {a: 1}.to_a, Hash.new.default, {a: 1}.any?, {}.none?, {a: 1}.min_by { |k, v| v }] }
t { h = {}; 1000.times { |i| h[i] = i * i }; [h.size, h[999], h.keys.last, h.sum { |k, v| v } % 1000, h.delete(500), h.size] }
t { h = {}; h[1] = :a; h[1.0] = :b; h[2**70] = :c; h["k"] = :d; [h, h[2**70], h[1]] }
t { s = "key"; h = {s => 1}; s << "x"; [h.keys, h["key"], h.keys.first.frozen?] }
t { [{a: 1}.sum([]), {a: 1}.zip([1]), {b: 1, a: 1}.min, {a: 2, b: 1}.sort_by(&:last).first, {a: 1}.reduce([]) { |acc, (k, v)| acc << k }] }
