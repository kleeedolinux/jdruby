def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { h = {a: 1}; [h.store(:b, 2), h.delete(:a), h.delete(:z), h.delete(:z) { |k| "no #{k}" }, h] }
t { h = {a: 1, b: 2, c: 3}; [h.delete_if { |k, v| v == 1 }, h.keep_if { |k, v| v < 3 }, h.select! { true }, h.reject! { false }, h] }
t { h = {a: 1}; [h.merge({b: 2}), h.merge({a: 5}) { |k, o, n| o + n }, h.merge!(c: 3), h.update(d: 4), h] }
t { h = {a: 1, b: 2}; [h.shift, h, h.clear, h.shift, h.empty?] }
t { h = {a: 1, b: 2}; [h.compare_by_identity.class, {"a" => 1}.compare_by_identity["a"], h.compact, {a: nil}.compact, {a: nil}.compact!] }
t { h = {b: 1, a: 2}; [h.sort.to_h, h.min_by(2) { |k, v| v }, h.sum([]), h.each_with_index.map { |(k, v), i| "#{k}#{v}#{i}" }] }
t { h = {a: 1, b: 2}; [h.filter_map { |k, v| v }, h.flat_map { |k, v| [k] * v }, h.group_by { |k, v| v.odd? }, h.each_with_object({}) { |(k, v), acc| acc[v] = k }] }
t { h = {a: 1}.freeze; h[:b] = 2 }
t { h = {a: 1, b: 2, c: 3}; [h.slice(:a, :c), h.except(:b), h.filter_map { _2 }, h.any? { |k, v| v > 2 }, h.all? { |(k, v)| v > 0 }, h.sum { _2 }] }
t { h = {}; h.default = 7; h.default_proc = proc { |hh, k| k }; [h[:q], h.default] }
t { h = {a: 1}; h.each { |k, v| h[:a] = v + 1 }; h }
t { h = {a: 1}; h.each { |k, v| h[:z] = 1 } }
