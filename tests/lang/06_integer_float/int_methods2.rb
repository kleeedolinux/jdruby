def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [10.digits, 0.digits, 255.digits(16), 6.pred, 6.succ, 6.next, -6.abs, 6.ord, 3.size, 10.pow(2), 2.pow(10, 1000), 7.integer?, 7.finite?, 7.infinite?] }
t { [10.times.to_a, 3.upto(6).to_a, 6.downto(3).to_a, 1.step(2, 0.5).to_a, 20.gcd(15), 20.lcm(15), 10.fdiv(3).round(3), 17.0 / 5, 17.divmod(5), -17.divmod(5)] }
t { [255.to_s(16).rjust(4, "0"), "%08b" % 10, 1234567.to_s.reverse.scan(/\d{1,3}/).join(",").reverse, 12.34.divmod(5), 10.0.to_i, 3.99.to_i, -3.99.to_i] }
t { [Integer.sqrt(24), Integer.sqrt(25), Math.sqrt(2).round(5), Math.cbrt(27), 10.0.floor, 10.9.floor, -10.1.floor, 7.5.round(half: :even), 6.5.round(half: :even)] }
t { [5.0 / 2, 5 / 2.0, 5.0.div(2), 5.0.modulo(2), -5.0.modulo(2), 5.0.remainder(-2), 2 ** 0.5 * 2 ** 0.5, 1e-9.zero?, 0.1 * 3 == 0.3] }
t { [100.clamp(1, 50), -1.clamp(0, 10), 3.7 % 1.2, 1_000_000.to_s.size, 123.digits.reverse.join.to_i, 1.0.eql?(1.0), 1 == 1.0, 1.hash == 1.0.hash, 17.bit_length] }
t { [rand(1), Random.new(42).rand(100).class, Random.rand(1.0).class, [1, 2, 3].shuffle(random: Random.new(3)).sort, Random.new(5).bytes(4).size, srand(1).class] }
t { [1.coerce(2.5), 2.5.coerce(1), 3.coerce(4), 1.0.to_r, 0.1r + 0.2r, 1/3r + 1/6r, (1/3r).round(2), (2/3r).to_f.round(3), 3.7.to_r.class] }
