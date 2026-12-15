def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [0.1 + 0.2, 1.0 - 0.9, 3.0 * 1.1, 1.0 / 3.0, 2.0**0.5, 10.0 % 3.0, -10.0 % 3.0, 10.0.divmod(3.0), 1e308 * 10, -1e308 * 10] }
t { [1.23.to_s, 1.0e10.to_s, 1.0e16.to_s, 1.0e15.to_s, 123456789012345.0, 0.0001, 0.00001, 1.0e-4, 5e-324, 2.2250738585072014e-308] }
t { [1.5.floor, 1.5.ceil, -1.5.floor, -1.5.ceil, 1.55.round(1), 1.45.round(1), 2.5.round(half: :up), 2.5.round(half: :down), 2.5.round(half: :even), 3.5.round(half: :even)] }
t { [1.23456.floor(2), 1.23456.ceil(2), -1.23456.floor(2), 12345.678.floor(-2), 12345.678.ceil(-2), 0.1.floor(20), 1.0.round(2)] }
t { [Float::INFINITY > 10**100, (Float::NAN == Float::NAN), [Float::NAN].include?(Float::NAN), 0.0 == -0.0, 0.0.eql?(-0.0), 1.0.hash == 1.hash] }
t { [3.7 % 1, 3.7.truncate, 3.7.to_r.class, 0.5.to_r, 0.1.rationalize(Rational(1, 100)), 3.0.to_i, 1e20.to_i, 1.5.floor.class] }
t { [Float::INFINITY.to_i] }
t { [Float::NAN.round] }
t { [1.0.nan?, 1.0.finite?, (1 / 0.0).infinite?, (-1 / 0.0).infinite?, 1.0.integer?, 1.0.zero?, 0.0.zero?, -1.0.negative?] }
t { [2.0.next_float > 2.0, 1.0.prev_float < 1.0, 10.0.abs, -10.5.abs, 3.0 <=> 2, 3.0 <=> nil, 1.0.coerce(2), 4.2.divmod(2)] }
