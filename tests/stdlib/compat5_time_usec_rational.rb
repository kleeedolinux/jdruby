# Time.utc/local with a Rational usec keep the part below one nanosecond (Time.parse, xmlschema)
require 'time'
p Time.utc(2023, 1, 1, 0, 0, 0, Rational(123456789123456789, 1000000000000)).subsec
p Time.local(2023, 1, 1, 0, 0, 0, Rational(1, 7)).subsec
p Time.utc(2023, 1, 1, 0, 0, 59, Rational(2999999, 3)).then { |t| [t.sec, t.min, t.subsec] }
p Time.utc(2023, 1, 1, 0, 0, 0, 1.5).subsec, Time.utc(2023, 1, 1, 0, 0, 0, 7).usec
s = "2023-01-01T00:00:00.123456789123456789Z"
t = Time.parse(s)
p t.subsec, t.nsec, t == Time.at(1672531200, 123456789, :nsec)
p Time.xmlschema(s).subsec, Time.iso8601("2023-01-01T00:00:00.5Z").subsec
p Time.parse("2023-01-01T00:00:00.123456789123456789123456789Z").subsec
