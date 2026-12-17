# al3: Time.new keyword forms (in: read without a Hash)
def show(t) = [t.year, t.month, t.day, t.hour, t.min, t.sec, t.utc_offset, t.utc?]
p show(Time.new(2000, 1, 2, 3, 4, 5, in: "+09:00"))
p show(Time.new(2000, 1, 2, 3, 4, 5, in: "UTC"))
p show(Time.new(2000, 1, 2, 3, 4, 5, in: "Z"))
p show(Time.new(2000, 1, 2, 3, 4, 5, in: 3600))
p show(Time.new(2000, 1, 2, 3, 4, 5, in: -1800))
p show(Time.new(2000, 1, 2, 3, 4, 5, in: nil)).first(6)
p show(Time.new(2000, 1, 2, 3, 4, 5, "+01:00"))
p show(Time.new("2000-01-02 03:04:05", in: "UTC"))
p show(Time.new("2000-01-02 03:04:05 +02:00", in: "UTC"))
p show(Time.new("2000-01-02 03:04:05.5", in: "-05:00")), Time.new("2000-01-02 03:04:05.5", in: "-05:00").subsec
p Time.new("2000-01-02 03:04:05.123456789", in: "UTC", precision: 3).nsec
p((Time.new(2000, in: "bogus") rescue [$!.class, $!.message]))
h = { in: "+03:00" }
p show(Time.new(2000, 1, 1, **h)), show(Time.new(2000, 1, 1, **{}, in: "UTC"))
e = {}
p show(Time.new(2000, 1, 1, 0, 0, 0, **e)).first(6)
class MyTime < Time; end
m = MyTime.new(2000, 1, 2, in: "UTC")
p m.class, show(m)
p Time.new(in: "UTC").utc?, Time.new(in: "+09:00").utc_offset
p Time.public_send(:new, 2001, 2, 3, in: "UTC").day, Time.send(:new, 2001, in: "+00:30").utc_offset
nw = Time.method(:new)
p nw.call(2002, in: "UTC").year, nw.(2003, 1, 1, in: 7200).utc_offset
p [2004, 2005].map { |y| Time.new(y, in: "UTC").year }
