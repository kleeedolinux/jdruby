def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [Hash.new, Hash.new(0)[:x], {a: 1, "b": 2, "c d": 3, 1 => 4, nil => 5}, {"k" => 1}.keys.first.frozen?, Hash[[[:a, 1], [:b, 2]]]] }
t { x = 1; y = 2; {x:, y:} }
t { [{a: 1, **{b: 2}}, {**{a: 1}, a: 2}, {a: 1}.merge({b: 2}, {c: 3}), [[1, 2], [3, 4]].to_h, %w[a b].zip([1, 2]).to_h, %w[a b].each_with_index.to_h] }
t { h = Hash.new { |hash, k| hash[k] = [] }; h[:a] << 1; h[:b] << 2; h[:a] << 3; [h, h.size] }
t { h = {b: 2, a: 1}; [h.to_a, h.sort.to_h, h.min_by { _2 }, h.sum { _2 }, h.keys, h.values, h.length] }
t { h = {a: 1, b: 2}; [h.filter_map { |k, v| k if v > 1 }, h.each_with_object([]) { |(k, v), a| a << k }, h.reduce(0) { |s, (k, v)| s + v }, h.find { |k, v| v == 2 }] }
t { [{a: 1}.frozen?, {a: 1}.to_h.equal?(nil), {a: {b: 1}}.dig(:a, :b), {a: [1, 2]}.dig(:a, 1), {a: 1}.assoc(:a), {a: 1}.rassoc(1), {a: 1}.flatten, {a: [1, 2]}.flatten(2)] }
t { [{a: 1, b: 2}.count, {a: 1}.entries, {a: 1, b: 2}.minmax_by { _2 }, {a: 1, b: 2}.sort_by { -_2 }.first, {a: 2, b: 1}.min_by(2) { _2 }, {a: 1}.each_slice(1).to_a] }
t { [{b: 1, a: 2}.sort { |x, y| x[1] <=> y[1] }, {a: 1, b: 2}.select { _2.even? }, {a: 1}.reject { true }, {a: 1, b: 2}.partition { _2 > 1 }, {a: 1}.group_by { _2 }] }
