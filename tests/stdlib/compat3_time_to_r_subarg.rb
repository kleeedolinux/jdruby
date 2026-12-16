# Time#to_r is always Rational; Time.at(sec, Rational, unit) keeps sub-ns; Duration-like numerics
p Time.at(946684800).to_r, Time.at(946684800).to_r.class
t = Time.at(946684800, Rational(123456000100, 1000), :usec).utc
p t.xmlschema(12), t.nsec, t.subsec
class N3 < Numeric; def initialize(v) = @v = v; def to_r = Rational(@v); def coerce(o) = [o, @v]; def floor = @v.floor; def -(o) = N3.new(@v - o); def *(o) = N3.new(@v * o); end
p((Time.at(0) + 1).to_i)
p Time.at(1.9).nsec, Time.at(1.1).nsec, (Time.at(0).utc + 0.1234560001).xmlschema(12), Time.at(-1.5).nsec, (Time.at(10) - 0.25).to_r
