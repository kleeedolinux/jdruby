def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [1.integer?, 1.0.integer?, 1.real?, 1.finite?, 1.0.infinite?, (1/0.0).infinite?, 1.zero?, 0.0.zero?, 5.nonzero?, 0.nonzero?] }
t { [3.7.round, 3.2.round, -3.5.round, 3.5.round, 4.5.round, 3.14159.round(3), 1234.0.round(-2), 1250.round(-2), 1350.round(-2), -1250.round(-2)] }
t { [10.0.to_s, 10.5.to_s, 1e2.to_s, 1e-5.to_s, 123456789.123.to_s, 0.1.to_s, (0.1 * 3).to_s, 1.23e+30.to_s, -0.0.to_s, 2.0e-7.to_s] }
t { [1.5.floor, 1.5.ceil, -1.5.truncate, 1.5.to_i, 1e10.to_i, 12.0.divmod(5), 13 % -4, -13 % 4, 13.remainder(-4), -13.remainder(4)] }
t { [7.to_f / 2, 7 / 2r] }
t { [Integer === 1, Float === 1.0, Numeric === 1r, Comparable === 1, (1..2) === 1.5, 1.class.ancestors.include?(Comparable), 2**100 > 2**99] }
t { [100.digits.sum, 0b1111.to_s(2).count("1"), 255.to_s(2).length, 1 << 62, (1 << 62).class, 1.0.next_float - 1.0 == Float::EPSILON] }
t { [3.14.to_i, 3.99.floor, -3.01.ceil, 5.0.round.class, 5.4.round(half: :even), 5.5.round(half: :even), 5.5.round(half: :down), 5.5.round(half: :up)] }
t { [1.0 / 3 * 3 == 1.0, 0.1 + 0.2 <=> 0.3, (0.1 + 0.2).round(15) == 0.3, 1e308 + 1e308, -(1e308 + 1e308), 2 ** 1023 * 2.0] }
t { [Float("1_000.5"), "12.5kg".to_f, "abc".to_f, ".5".to_f, "1e".to_f] }
t { Float("0x1A") }
