def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [Complex(3, 4) + 1, Complex(3, 4) * 2, Complex(3, 4) / 2, Complex(3, 4) - Complex(1, 1), Complex(3, 4) ** 2, Complex(1, 1) ** -1] }
t { [Complex(3, 4).abs, Complex(3, 4).abs2, Complex(3, 4).arg.round(6), Complex(3, 4).polar.map { _1.round(6) }, Complex(3, 4).conj, Complex(3, 4).rect] }
t { [Complex(1.5, 2).to_s, Complex(-1, -2).inspect, Complex(0, 1).to_s, Complex(Rational(1, 2), 1).inspect, Complex(1, Rational(1, 3)).to_s, Complex(1, -0.0).to_s] }
t { [Complex("1+2i"), Complex("-3.5-1i"), Complex("4i"), Complex("7"), "2+3i".to_c, "x".to_c, Complex("1e2+1i")] }
t { Complex("junk") }
t { Complex(nil) }
t { [Complex(1, 2) == Complex(1, 2), Complex(2, 0) == 2, 2 == Complex(2, 0), Complex(1, 2).eql?(Complex(1, 2)), Complex(1, 2).hash == Complex(1, 2).hash] }
t { [3 + Complex(1, 1), 3 * Complex(1, 1), 1.5 - Complex(0, 1), Rational(1, 2) * Complex(2, 2), Complex::I ** 2] }
t { [Complex(3, 0).to_i, Complex(3.5, 0).to_f, Complex(1, 0).to_r, Complex(1, 2).real?, Complex(0, 0).zero?, Complex(1, 2).finite?] }
t { Complex(1, 2).to_i }
t { Complex(1, 2) <=> Complex(1, 2) }
t { [Complex(2, 0) <=> 1, Complex.rectangular(1, 2), Complex.polar(1, Math::PI / 2).real.abs < 1e-15, 5.i, 2.to_c, 1.5.to_c.real] }
