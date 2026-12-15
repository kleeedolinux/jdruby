def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { h = Hash.new(0); "hello world".each_char { h[_1] += 1 }; h.sort_by { [-_2, _1] }.first(3) }
t { h = Hash.new { |hash, key| hash[key] = key.to_s * 2 }; [h[:ab], h.keys, h.fetch(:zz, :none), h.key?(:zz)] }
t { h = Hash.new([]); h[:a] << 1; [h, h[:b], h.default] }
t { h = Hash.new { [] }; h[:a] << 1; [h, h[:a]] }
t { h = Hash.new(5); [h.default, h.default_proc, h.to_a, h.fetch(:x, 9), h.dig(:x), h.values_at(:x, :y)] }
t { h = Hash.new { |_, k| k * 3 }; [h.default, h.default(4), h.default_proc.arity, h.default_proc.lambda?] }
t { h = {}; h.default_proc = ->(hh, k) { hh[k] = k.size }; [h["abc"], h] }
t { h = Hash.new(1); h.default = nil; [h[:x], h.default_proc] }
t { Hash.new(1) { 2 } }
t { h = {a: 1}; h.default = 0; dup = h.dup; clone = h.clone; [dup[:zz], clone[:zz], h.merge({})[:zz], h.select { true }[:zz], h.to_h[:zz]] }
