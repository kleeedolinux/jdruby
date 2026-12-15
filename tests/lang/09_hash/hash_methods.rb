h = {b: 2, a: 1}
h[:c] = 3
p h, h.keys, h.values, h.size, h[:a], h[:zz], h.fetch(:a), h.fetch(:zz, 0), h.fetch(:zz) { |k| k.to_s }, h.key?(:a), h.value?(3)
p h.map { |k, v| [k, v * 2] }.to_h, h.select { |k, v| v > 1 }, h.reject { |k, v| v > 1 }, h.min_by { |k, v| v }, h.sort_by { |k, v| -v }
p h.to_a, h.invert, h.transform_values { _1 * 10 }, h.transform_keys(&:to_s), h.filter_map { |k, v| k if v.odd? }, h.sum { |k, v| v }
p h.merge({d: 4}), h.merge({a: 100}) { |k, o, n| o + n }, h.any? { |k, v| v > 2 }, h.all? { |k, v| v > 0 }, h.count, h.find { |k, v| v == 2 }
h.delete(:b)
h.each { |k, v| print k, "=", v, " " }
puts
h.each_pair { |k, v| print k, v }
h.each_with_index { |(k, v), i| print i, k, v }
puts
d = Hash.new(0)
"hello world".each_char { |c| d[c] += 1 }
p d, d["zz"], d.key?("zz"), d.default
l = Hash.new { |hash, k| hash[k] = k * 2 }
p l[2], l[5], l, l.default_proc.class
p h.dig(:a), {a: {b: {c: 1}}}.dig(:a, :b, :c), h.to_a.flatten, h.first, h.first(1), h.empty?, {}.empty?, h.length
p h.group_by { |k, v| v.odd? }, h.partition { |k, v| v > 1 }, h.each_with_object({}) { |(k, v), m| m[v] = k }, h.sort.first, h.keys.sort
s = {"str" => 1, 2 => :two, nil => 0, [1, 2] => "ary", 1.5 => :f, {x: 1} => :h}
p s, s[[1, 2]], s[nil], s[1.5], s[{x: 1}], s[2.0], s.compact, {a: nil}.compact, s.key(:two)
m = {a: 1}
m.store(:b, 2); m.update(c: 3); m.merge!(d: 4) ; m.delete_if { |k, v| v == 2 }; m.keep_if { |k, v| v < 4 }
p m, m.slice(:a, :zz), m.except(:a), m.values_at(:a, :c), m.fetch_values(:a), m.assoc(:a), m.eql?({a: 1, c: 3}), m == {c: 3, a: 1}
p m.frozen?, m.dup.equal?(m), m.to_h { |k, v| [v, k] }, m.inspect, m.to_s, {1 => 2}.to_s, m.hash == {a: 1, c: 3}.hash, Hash[[[1, 2]]]
x = {b: 1, a: 2}
p x.min_by { |k, v| v }, x.sort.to_h, x.sum { |k, v| v }, x.each_slice(1).to_a, x.zip([1, 2]), x.reduce(0) { |acc, (k, v)| acc + v }
p x.compare_by_identity.class, x.filter_map { |k, v| v }, x.each_entry.to_a, x.entries, x.clear, x.default = 5, x[:q]
def kws(**kw) = kw
p kws(a: 1, "b": 2), kws(**{c: 3}), {a: 1, **{b: 2}}, {"k#{1}": 1}
a1, b1 = 1, 2
p({a1:, b1:})
begin; {a: 1}.fetch(:b); rescue KeyError => e; puts e.message; end
fz = {a: 1}.freeze
begin; fz[:b] = 1; rescue => e; puts e.class, e.message; end
