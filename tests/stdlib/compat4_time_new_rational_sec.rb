# Time.new / Time.utc / Time.local keep a Rational or Float second exactly (CRuby); used by
# date_core's DateTime#to_time (activesupport time_travel_test usec)
r = 44 + Rational(3602879701896397, 36028797018963968)
p Time.new(2004, 11, 24, 1, 4, r).subsec, Time.new(2004, 11, 24, 1, 4, r, "-05:00").subsec
p Time.utc(2004, 11, 24, 1, 4, r).subsec, Time.local(2004, 11, 24, 1, 4, r).subsec
p Time.new(2004, 11, 24, 1, 4, 44.1).subsec, Time.utc(2000, 1, 1, 0, 0, Rational(1, 3)).subsec
p Time.utc(2000, 1, 1, 0, 0, Rational(1, 3)).nsec, Time.utc(2000, 1, 1, 0, 0, 1.5).subsec
t = Time.utc(2000, 1, 1, 0, 0, r)
p t == Time.utc(2000, 1, 1, 0, 0, 44) + Rational(3602879701896397, 36028797018963968), t.to_r
