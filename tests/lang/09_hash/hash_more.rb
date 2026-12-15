def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { h = {a: 1, b: 2, c: 3}; [h.min_by(2) { _2 }, h.sum { _2 }, h.sort_by { -_2 }.to_h, h.each_slice(2).to_a, h.find_all { _2 > 1 }, h.zip([1, 2, 3]).first] }
t { h = {"x" => 1}; h.default = 0; [h["y"], h.fetch("x"), h.dig("x"), h.to_a, h.key(1), h.any? { |k, v| v > 0 }, h.count, h.size] }
t { h = {a: 1}; h2 = h.dup; h2[:b] = 2; [h, h2, h.equal?(h2), h.merge(h2) == h2] }
t { h = {a: 1, b: 2}; [h.filter_map { "#{_1}#{_2}" }, h.map { |k, v| v }, h.to_a.transpose, h.inject(0) { |s, kv| s + kv[1] }, h.each_with_index.to_a] }
t { h = {}; [h.empty?, h[:x], h.fetch(:x, :d), h.store(:x, 1), h.length, h.delete(:x), h.empty?] }
t { h = {b: 1, a: 2}; [h.sort.first, h.min, h.max, h.sort_by(&:last).last, h.keys.sort, h.values.sum, h.invert, h.key(2)] }
t { h = {a: [1, 2], b: [3]}; [h.transform_values(&:size), h.sum { _2.size }, h.flat_map { _2 }, h.map { |k, (x, *)| x }, h.select { _2.size > 1 }.keys] }
t { h = {a: 1}; h.compare_by_identity; [h.compare_by_identity?, h[:a], {}.compare_by_identity?] }
t { h = Hash.new { |hh, k| hh[k] = k * 2 }; [h[2], h.fetch(3, :no), h.key?(3), h.size, h.to_a] }
t { [{a: 1}.member?(:a), {a: nil}.compact, {a: 1, b: nil}.compact.size, {a: 1}.sum([]), {a: 1}.min_by { _2 }, {}.max_by { _2 }] }
t { {a: 1}.fetch(:b) }
t { {a: 1}.freeze.delete(:a) }
t { {a: 1}.to_a.to_h { |k, v| [k] } }
