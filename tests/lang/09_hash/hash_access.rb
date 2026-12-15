def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { h = {a: 1, b: 2}; [h[:a], h[:z], h.fetch(:a), h.fetch(:z, 0), h.fetch(:z) { |k| k.to_s }, h.dig(:a), h.key(2), h.values_at(:a, :z), h.fetch_values(:a, :b)] }
t { {a: 1}.fetch(:z) }
t { h = Hash.new(5); [h[:x], h.fetch(:x, 1), h.size, h.default, Hash.new { |hh, k| hh[k] = k.to_s * 2 }[:ab]] }
t { h = Hash.new { |hh, k| k * 2 }; [h[3], h.size, h.default_proc.class, h.to_a] }
t { h = {}; h[:a] = 1; h["b"] = 2; h[[1]] = 3; h[nil] = 4; [h, h.keys, h.values, h.length, h.key?(nil), h.include?([1]), h.member?(:x), h.value?(4)] }
t { h = {b: 1, a: 2}; [h.min_by { |k, v| v }, h.sort, h.sort_by { |k, v| v }, h.max_by { |_, v| v }, h.sum { |k, v| v }, h.count { |k, v| v > 1 }] }
t { h = {a: 1, b: 2, c: 3}; [h.select { |k, v| v > 1 }, h.reject { |k, v| v > 1 }, h.filter_map { |k, v| k if v.odd? }, h.find { |k, v| v == 2 }, h.partition { |k, v| v < 2 }] }
t { h = {a: 1, b: 2}; [h.map { |k, v| [k, v * 2] }.to_h, h.to_h { |k, v| [v, k] }, h.transform_values { _1 * 10 }, h.transform_keys(&:to_s), h.transform_keys(a: :x), h.invert] }
t { h = {a: {b: {c: 1}}}; [h.dig(:a, :b, :c), h[:a][:b], h.dig(:x, :y), h.to_a.flatten] }
t { {a: 1}.dig(:a, :b) }
