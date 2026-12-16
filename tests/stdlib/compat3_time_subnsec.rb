# Time keeps the part below one nanosecond of a Rational (Rails xmlschema(12))
t = Time.at(Rational(1_234_567_890_123_456_789, 1_000_000_000_000)).utc
p t.nsec, t.subsec, t.to_r
p t.xmlschema(12), t.strftime("%12N"), t.iso8601(9)
u = Time.at(Rational(1, 3)).utc
p u.nsec, u.subsec, u.xmlschema(15)
p u == Time.at(Rational(1, 3)), u <=> Time.at(Rational(1, 3) + Rational(1, 10**12)), u.eql?(Time.at(0, 333333333, :nsec))
v = u + Rational(1, 3)
p v.nsec, v.subsec, (v - Rational(2, 3)) == Time.at(0).utc
p Time.at(u).subsec, u.getlocal("+09:00").subsec, u.dup.subsec
p Time.at(1.5).nsec, Time.at(Rational(3, 2)).subsec
