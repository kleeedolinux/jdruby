def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [(1..Float::INFINITY).lazy.map { _1 * 2 }.select { _1 % 3 == 0 }.first(3), (1..).lazy.reject(&:odd?).first(2), (1..20).lazy.take_while { _1 < 5 }.to_a] }
t { [(1..).lazy.drop_while { _1 < 5 }.first(2), (1..).lazy.filter_map { _1 * 2 if _1.even? }.first(3), (1..3).lazy.flat_map { [_1, _1] }.to_a, (1..).lazy.take(3).to_a] }
t { [(1..3).lazy.map { _1 + 1 }.force, (1..3).lazy.class, (1..3).lazy.eager.class, (1..).lazy.with_index.map { |x, i| x * i }.first(3), (1..).lazy.uniq { _1 % 3 }.first(3)] }
t { [(1..).lazy.zip(10..).first(2), (1..).lazy.each_slice(2).first(2), (1..3).lazy.compact.to_a] }
t { e = (1..).lazy.map { _1 * 2 }; [e.first, e.first(2)] }
