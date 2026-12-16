# Time keeps a sub-nanosecond Rational part (CRuby 4.0.9)
t = Time.at(Rational(1, 3), in: "UTC")
p t.subsec
p t.nsec
p t.to_r
t2 = Time.at(0, Rational(1, 3), :nsec, in: "UTC")
p t2.subsec, t2.to_r
p (t2 + Rational(2, 3) / 1_000_000_000).nsec
t3 = Time.utc(2000, 1, 1, 0, 0, Rational(1, 3))
p t3.subsec, t3.usec, t3.nsec
p Time.at(Rational(1, 3), in: "UTC") == Time.at(Rational(1, 3), in: "UTC")
p Time.at(Rational(1, 3), in: "UTC") <=> Time.at(Rational(333333333, 1_000_000_000), in: "UTC")
p (Time.at(Rational(2, 3), in: "UTC") - Time.at(Rational(1, 3), in: "UTC"))
p Time.at(1.1, in: "UTC").subsec
p Time.at(Rational(1, 3), in: "UTC").round(3).subsec
p Time.at(Rational(1, 3), in: "UTC").floor(10).subsec
p Time.at(Rational(1, 3), in: "UTC").ceil(10).subsec
p Time.at(Rational(1, 3), in: "UTC").round(12).subsec
p Time.at(Rational(1, 3), in: "UTC").ceil(9).subsec
p Time.at(Rational(1, 3), in: "UTC").floor(9).subsec
p Time.at(Rational(2, 3), in: "UTC").round(11).subsec
p Time.at(Rational(1, 1_000_000_000_000), in: "UTC").ceil(9).nsec
p Time.at(Rational(999_999_999_999, 1_000_000_000_000), in: "UTC").round(10).to_r
p Time.at(5, in: "UTC").ceil(3).to_r
p Time.at(Rational(1, 3), in: "UTC").ceil(0).to_i
