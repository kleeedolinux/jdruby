# compat11: Time offsets as exact numbers (Rational/Float), "+00:60" format error,
# deconstruct_keys with a key list
p Time.new(2000, 1, 1, 0, 0, 0, Rational(7200, 1)).utc_offset
p Time.new(2000, 1, 1, 0, 0, 0, 3600.0).utc_offset
p Time.at(0).getlocal(Rational(-3600)).utc_offset, Time.at(0).localtime(1800r).utc_offset
["+00:60", "+00:00:60"].each do |o|
  Time.new(2000, 1, 1, 0, 0, 0, o)
rescue ArgumentError => e
  p e.message
end
begin
  Time.new(2000, 1, 1, 0, 0, 0, "+24:00")
rescue ArgumentError => e
  p e.message
end
t = Time.utc(2022, 10, 5, 13, 30)
p t.deconstruct_keys(nil)
p t.deconstruct_keys([:year, :foo, :zone]), t.deconstruct_keys([])
begin
  t.deconstruct_keys(1)
rescue TypeError => e
  p e.message
end
o = Class.new(Numeric) { def to_r = Rational(10) }.new
p (Time.at(100) + o).to_i, (Time.at(100) - o).to_i, (Time.at(Rational(11, 10)) + Rational(9, 10)) == Time.at(2)
["1", "0.1", nil, Object.new].each do |x|
  Time.now + x
rescue TypeError => e
  p e.class
end
t = Time.utc(2000)
p t.to_s.encoding, t.inspect.encoding, t.zone.encoding
r = Object.new
def r.<=>(o) = 5
p Time.now <=> r
r2 = Object.new
def r2.<=>(o) = -0.5
p Time.now <=> r2
