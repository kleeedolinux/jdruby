def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { h = {}; 10.times { |i| h[i] = i }; h.delete(3); h[3] = :new; h.keys }
t { h = {b: 2, a: 1}; h[:c] = 3; h.delete(:b); h[:b] = 4; h.to_a }
t { h = {a: 1}; h.each { |k, v| h.delete(k) }; h }
t { h = {a: 1, b: 2}; h.reject! { |k, v| v > 5 } }
t { h = {a: 1, b: 2}; h.select! { |k, v| v > 0 } }
t { h = {a: 1, b: 2}; [h.filter_map { |k, v| [k, v] if v > 1 }, h.min_by { -_2 }, h.sort_by { |k, v| -v }.map(&:first)] }
t { h = {a: 1}; h.rehash; h.compare_by_identity; s = "k"; h[s] = 1; h["k"] = 2; h.size }
t { h = Hash.new { |hh, k| "no #{k}" }; [h[:x], h.size, h.fetch(:x, 0), h.dig(:x)] }
t { h = {1 => :a, 1.0 => :b, 1r => :c}; [h.size, h[1], h[1.0]] }
t { h = {[1, 2] => :arr, {k: 1} => :hash, nil => :nil, true => :t}; [h[[1, 2]], h[{k: 1}], h[nil], h[true]] }
# CRuby uses a one-byte hash hint for small tables. A random collision
# can allow a lookup even before rehash. Use distinct hints for this check.
class MutableArrayKey < Array
  def hash = length
end
t { a = MutableArrayKey[1]; h = {a => 1}; a << 2; key = MutableArrayKey[1, 2]; [h[key], h.rehash[key]] }
t { a = [1]; h = {a => 1}; a << 2; [h.keys.first.equal?(a), h.rehash[[1, 2]]] }
t { h = {a: 1, b: 2, c: 3}; [h.first, h.first(2), h.take(1), h.drop(2), h.each_slice(2).map(&:to_h)] }
t { h = {a: 1}; h.default = :d; [h[:zz], h.to_a, h.merge({b: 2})[:zz]] }
