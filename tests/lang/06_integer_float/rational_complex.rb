def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [Rational(1, 2), Rational(2, 4), Rational(3), Rational("2/3"), Rational(1, 2) + Rational(1, 3), Rational(1, 2) * 2, Rational(1, 2) / 3, Rational(3, 4) - 1] }
t { [Rational(1, 2) + 0.5, 1 + Rational(1, 2), Rational(1, 2) == 0.5, Rational(1, 2) <=> Rational(2, 3), Rational(7, 2).floor, Rational(7, 2).ceil, Rational(7, 2).round, Rational(-7, 2).round, Rational(7, 2).truncate] }
t { [Rational(1, 3).to_f, Rational(5, 2).to_i, Rational(1, 2).numerator, Rational(1, 2).denominator, Rational(-1, 2).abs, Rational(1, 2) ** 2, Rational(1, 2) ** -2, 3.to_r, 0.75.to_r] }
t { Rational(1, 0) }
t { [1.quo(3), 6.quo(3), 1r / 3, 3r, 2/3r, 0.5r, Rational(1, 2).inspect, Rational(1, 2).to_s, Rational(1, 2).zero?, Rational(0).zero?] }
t { [Complex(1, 2), Complex(1, 2) + Complex(3, 4), Complex(1, 2) * Complex(3, 4), Complex(1, 2) - 1, Complex(3, 4).abs, Complex(1, 2).conjugate, Complex(1, 2).real, Complex(1, 2).imaginary] }
t { [Complex(1, 2) == Complex(1, 2), Complex(3, 0) == 3, Complex(1, 2).rectangular, 2i, 1 + 2i, (1 + 2i) * 1i, Complex(1.5, 2).to_s, Complex(1, -1).inspect, Complex(0, 1) ** 2] }
t { [Complex("1+2i"), Complex("3"), Complex("-2i"), 3.to_c, 1.5.to_c, Complex(1, 2).real?, 1.real?, 5.imaginary, Complex::I * Complex::I] }
t { Complex(1, 2).to_i }
t { [Complex(3, 0).to_i, Complex(1, 1) / Complex(1, 1), Complex(4, 2) / 2, Complex(1, 2).abs2, Complex.polar(2, 0), Complex(1, 0).arg] }
