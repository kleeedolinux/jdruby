r = (1..10)
p r.sum, r.size, r.to_a.last, r.step(3).to_a, r.include?(5.5), r.cover?(2..3), r.min, r.max, r.minmax
p (1...10).size, (1.0..2.0).include?(1.5), ('a'..'e').step(2).to_a, (1..).first(3), (..5).include?(3)
p (1..10) % 4, ((1..10) % 4).to_a rescue p $!.class
p 10.downto(7).to_a, 1.upto(3).map { _1 * 2 }, 3.times.to_a, 0.step(1, 0.25).to_a
p 7.0.floor, 7.5.round, -7.5.round, 7.25.round(1), 1e20.to_i, 2**62, 2**62 - 1 + 1, (2**62).class
p 10.digits, 255.digits(16), 6.pow(2, 5), Integer.sqrt(17), 17.0 ** 0.5, 10 ** -2, 4 ** 0.5
p 1.0.nan?, (0.0 / 0.0).nan?, 1.0.infinite?, (1 / 0.0).infinite?, 3.14.to_r.class, 0.5.rationalize
p 3.7 % 1, -3.7.abs, 5.0 / 2, 5 / 2.0, 5.divmod(3), -5.divmod(3), 5.remainder(-3), -5 % 3
p Integer("0x1A", 16) rescue p Integer("1A", 16)
p Float("1.5"), "3.9kg".to_f, "12abc".to_i, "abc".to_i , " 42 ".strip.to_i
p 1234567.to_s.reverse.scan(/\d{1,3}/).join(",").reverse
p 100.clamp(1, 50), -1.clamp(0..), 3.14.truncate(1), 12.34.ceil(-1), 0.1 * 3, (0.1 * 3).round(2)
p 1_000_000.to_s, 1e6.to_s, 1.0e-4.to_s, 123456789.123456789, 1.0 / 3 * 3 == 1.0
p 2.0.to_i.class, 2.5.to_s, 2.to_f, 10.to_c rescue p $!.class
p Rational(1, 3) + Rational(1, 6), 3r / 4, Complex(1, 2) * Complex(3, 4), 1/3r
p 5.bit_length, 255.to_s(16).rjust(4, "0"), "%.3d" % 7, 0b1111.count_ones rescue p $!.class
p [1, 2, 3].sum(0.0), [0.1] * 3 == [0.1, 0.1, 0.1], 10.fdiv(4), 7.lcm(3), 12.gcd(18)
p (1..4).each_slice(2).to_a, (1..6).each_cons(3).count, (1..3).reduce(:*), (1..3).zip(4..6)
p 3.14.class, 3.class, (2**100).class, 3.14.integer?, 3.integer?, 3.0 == 3, 3.0.eql?(3), 3.hash == 3.hash
x = 5
x += 0.5
p x, x.class
p 1 <=> "a", (1 < "a" rescue $!.class)
p 0.1 + 0.2 == 0.3, (0.1 + 0.2 - 0.3).abs < Float::EPSILON, Float::MAX > 1e300, Float::MIN.positive?
p -2 ** 2, (-2) ** 2, 2 ** 3 ** 2, -2.abs, 10 - -3, +-3
