def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [7 / 2, -7 / 2, 7 % 3, -7 % 3, 7.divmod(2), -7.divmod(2), 7.fdiv(2), 2**10, 2**-1, (-2)**2, -2**2, 0**0] }
t { [7 / 0] }
t { [7 % 0] }
t { [7.0 / 0, -7.0 / 0, (0.0 / 0).nan?, 7.divmod(-2), 7.0.divmod(2), -7.5.divmod(2), 2**64, 2**100 % 7] }
t { [5 & 3, 5 | 3, 5 ^ 3, ~5, 1 << 10, 1024 >> 3, -1 >> 10, 1 << -1, 5[0], 5.bit_length, (2**70).bit_length] }
t { [10.gcd(4), 10.lcm(4), 10.gcdlcm(4), 255.to_s(2), 255.to_s(16), "ff".to_i(16), 3.14.to_i, 10.pred, 10.succ, -5.abs, 5.magnitude] }
t { [1.0 / 3, 2.0 / 3, 10.0, 1e20, 1e16, 1.0e-5, 123456789.123456789, 100.0.to_s, 1.5e300 * 1e10, -0.0, 2.5.floor, -2.5.ceil] }
t { [3.7.floor, 3.2.ceil, -3.7.truncate, 3.14159.round(2), 1234.5.round(-2), 12.5.round, 13.5.round, 2.675.round(2), 0.5.round, 1.5.round, -1.5.round] }
t { [Integer("12"), Integer("-0b101"), Integer("0o17"), Integer("0x1f"), Integer(" 42\n"), Integer("1_000"), Float("3.5"), Float("1e-2")] }
t { Integer("abc") }
t { Integer("12", 1) }
t { Float("") }
t { [Integer("ff", 16), Integer("z", 36)] }
t { Integer(nil) }
t { Integer("08") }
t { [1 <=> 2, 2 <=> 2.0, 1 <=> "a", 1 == 1.0, 1.eql?(1.0), 1.equal?(1), 3.between?(1, 5), 3.clamp(4, 6), 1.5.clamp(1, 2)] }
