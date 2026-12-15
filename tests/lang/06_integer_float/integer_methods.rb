p 10.times.sum, 5.digits, 1234.digits, 10.pow(3), 10.pow(3, 7), 3.zero?, 0.zero?, 5.positive?, -5.negative?
p 5.even?, 5.odd?, 17.to_f, 17.to_s, 17.inspect, 17.chr, 65.chr, 3.7.to_i, Integer("0x1A", 16) rescue p $!
p Integer("42"), Integer("0b11", 2), Integer("  12  "), Float("1.5"), "1e3".to_f, 12.34.to_s, 1e2.to_i
p 100.digits(16), 255.bit_length, (2**64).bit_length, -1.bit_length, 5[0], 5[1], 6.anybits?(3), 6.allbits?(6)
p (1..5).reduce(:*), (1..20).reduce(:*), (1..25).reduce(:*), 30.downto(28).to_a
big = 123456789012345678901234567890
p big, big.class, big + 1, big * big, big / 7, big % 97, -big, big.to_s.length, big == big + 0, big.hash == (big + 0).hash
p big.to_f, (big ** 3).to_s[-10..], big.digits.first(3), Integer.sqrt(big), big.even?
p 4611686018427387904.class, 4611686018427387903 + 1 - 1, (2**62) * 2 / 4, 2**62 == 4611686018427387904
p 7.ceil(-1), 15.round(-1), 25.round(-1, half: :even), 14.floor(-1), 1234.567.round(-2), 1234.567.floor(1)
p 10.fdiv(4), 10.quo(4), 7.remainder(-3), -7.remainder(3), 7.modulo(-3), 2**0.5, 4**0.5, 8 ** (1.0/3)
p 1.0.to_i, 1.9.to_i, -1.9.to_i, 1.5.rationalize(Rational(1, 100)), 0.75.to_r, 3.to_r, 3.to_c
p Float::INFINITY, -Float::INFINITY, Float::NAN.nan?, Float::EPSILON, Float::MAX, Float::MIN, Float::DIG
p 1.23456789012345e-7, 123456789012345680.0, 1.0e23, 9007199254740993, 0.1 * 3, 1.1 - 1.0, 2.0 ** 0.5
p Math.sqrt(16), Math::PI, Math.sin(0), Math.cos(0), Math.log(Math::E), Math.log2(8), Math.log10(1000), Math.hypot(3, 4)
p 3.14.truncate(1), 3.15.round(1), 2.5.round, 3.5.round, -2.5.round, 2.5.round(half: :even), 2.5.round(half: :down)
p 1.0.eql?(1.0), 1.0 == 1, 1.0.equal?(1.0), 1.hash == 1.0.hash, 0.1 + 0.2 == 0.3, (0.1 + 0.2 - 0.3).abs < Float::EPSILON
p 10.coerce(2.5), 1.5.coerce(2), 5.clamp(..3), 5.clamp(7..), rand(1).class, Integer === 3, Numeric === 3.0, (3.0).integer?
