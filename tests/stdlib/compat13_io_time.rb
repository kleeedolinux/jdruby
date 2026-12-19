# Numeric and calendar arguments, timezone conversion, and Marshal round trips.
ENV["TZ"] = "UTC"

def outcome
  yield
rescue StandardError => e
  e.class
end

int = Object.new
def int.to_int = 13
frac = Class.new(Numeric) { def to_r = 5r / 2 }.new
only_r = Object.new
def only_r.to_r = 5r / 2
p [Time.at(int), Time.at(frac), Time.at(0, int), Time.at(0, frac)].map(&:to_r)
p [only_r, "0", nil].map { |x| outcome { Time.at(x) } }
p outcome { Time.at(Time.utc(2000), 10) }
[:nsec, :usec, :millisecond].each do |unit|
  p [123.5, -0.5, 1r / 3].map { |v| Time.at(1, v, unit).to_r }
end
[:utc, :local].each do |ctor|
  [0, 2, 99r / 10, 1.75, -1, 1_000_000].each do |us|
    p outcome { Time.public_send(ctor, 2001, 1, 1, 12, 0, 1.75, us).then { |t| [t.sec, t.subsec] } }
  end
end

stamp = "2021-12-25T00:00:00.123456789876+09:00"
p [Time.new(stamp).subsec, *[nil, -1, 0, 3, 10, 12].map { |n| outcome { Time.new(stamp, precision: n).subsec } }]
[" 2020-01-01 00:00:00", "2020-01-01 00:00:00 ", "2020-02-02 12:30",
 "2020-01-01T15", "2020-01-01 00:00:00. +0900", "2020-1-01 00:00:01",
 "2020-01-01T00:00:00+0900 abc", stamp.encode("UTF-16LE")].each do |s|
  p outcome { Time.new(s) }
end
p outcome { Time.new(2000, 1, 1, 0, 0, 0, "UTC", in: "+01:00") }

utc = Time.utc(2007, 1, 9, 12)
[7201r / 2, -7201r / 2, 7245.5].each do |offset|
  t = utc.getlocal(offset)
  p [t.utc_offset, t.to_i, t.strftime("%T %::z"), t.getutc == utc]
  local = Time.new(2007, 1, 9, 12, 0, 1r / 2, offset)
  p [local.utc_offset, local.to_r, local.getutc.to_r]
end
p Time.utc(2022).strftime("%-z %-:z %-::z |%-_10z|%-10z|%-010:z|%-_10:z|%-_10::z|")
p outcome { utc.freeze.localtime }
ENV["TZ"] = "EST5"
est = Time.local(2001, 1, 1)
ENV["TZ"] = "UTC"
p [est.localtime.utc_offset, est.getlocal.utc_offset]

class ExampleTimeZone
  attr_reader :name
  def initialize(name) = @name = name
  def local_to_utc(t) = t - 5_400
  def utc_to_local(t) = t + 5_400
  def abbr(t) = "EX"
end
class TimeWithLookup < Time
  def self.find_timezone(name) = ExampleTimeZone.new(name)
end
z = ExampleTimeZone.new("Test/Zone")
[Time.new(2000, in: z), TimeWithLookup.new(2000, in: "Test/Zone"),
 TimeWithLookup.utc(2000).getlocal("Test/Zone")].each do |t|
  p [t.zone.name, t.utc_offset, t.strftime("%Z %z"), (t + 1).zone.name]
  loaded = Marshal.load(Marshal.dump(t))
  p [loaded == t, loaded.utc_offset, loaded.zone.class,
     loaded.zone.is_a?(String) ? loaded.zone : loaded.zone.name]
end

local_only = Object.new
def local_only.local_to_utc(t)
  Struct.new(:to_i).new(t.to_i - 3600)
end
p Time.new(2001, in: local_only).utc_offset
p outcome { Time.at(0, in: local_only) }
utc_only = Object.new
def utc_only.utc_to_local(t) = t.to_i + 86_400
p outcome { Time.at(0, in: utc_only) }
p outcome { Time.new(2000, in: utc_only) }

ENV["TZ"] = "right/UTC"
before = Time.utc(1972, 6, 30, 23, 59, 59)
inserted = Time.utc(1972, 6, 30, 23, 59, 60)
p [(before + 1).sec, inserted.sec, inserted.to_i, (before + 2).sec]
ENV["TZ"] = "UTC"
p Time.utc(1972, 6, 30, 23, 59, 60).sec

# ISO weeks crossing year boundaries, field flags and format encodings.
t = Time.utc(2001, 2, 3, 4, 5, 6)
p [1999, 2000, 2010, 2016, 2021].map { |yr|
  (1..4).map { |day| Time.utc(yr, 1, day).strftime("%G-%V-%u") }
}
p Time.utc(-1, 2, 3, 4, 5, 6).strftime("%Y %G %v %c %F")
p t.strftime("%EY %OY %Om %Ou %Ex %EC |%_5%|%3n|%3t|%+|%::::z|%:Y|")
p t.strftime("%#^A %^#P %^#p %#Z|%#c|%^c|")
p [t.ctime, t.asctime, t.xmlschema, t.iso8601(9)].map { |x| x.encoding.name }
p outcome { t.xmlschema(2, 3) }
p ["%Y".b, "%Y".encode("Shift_JIS"), "%Y".encode("UTF-16BE"), "\xFF%y".b].map { |f|
  outcome { v = t.strftime(f); [v.encoding.name, v.bytes] }
}
p outcome { t.strftime("%1000000000N").size }
p t.strftime("%3141592653589793238462643383279502884197169399375105820974944592307816N")

zone = Object.new
def zone.utc_to_local(t) = t + 5_400
def zone.strftime(fmt, t) = "#{fmt}/#{t.hour}"
p t.getlocal(zone).strftime("%%Z|%Z|%8Z|%#Z")
def zone.abbr(tm) = :EX
p t.getlocal(zone).strftime("%%Z|%Z|%8Z|%#Z")

[:ceil, :floor, :round].each do |op|
  t = Time.at(-1r/2, in: z)
  p [op, t.public_send(op, nil).to_r, t.public_send(op, 3).zone == z,
     outcome { t.public_send(op, -1) }, outcome { t.public_send(op, 2, 3) }]
end
[-12345, 0, 1899, 1900, 1970, 67435, 67436, 1234567].each do |year|
  t = Time.utc(year, 2, 3, 4, 5, Rational(123_456_789, 1_000_000_000))
  t.instance_variable_set(:@mark, 42)
  raw = t.send(:_dump)
  v = Time.send(:_load, raw)
  p [raw.bytes, raw.instance_variable_get(:@mark), v == t, v.instance_variable_get(:@mark),
     Marshal.load(Marshal.dump(t)) == t]
end
[1, 10, 99, 120, 987].each do |ns|
  t = Time.at(0, ns, :nsec).utc
  p Marshal.dump(t).bytes
end
raw = Time.utc(1899).send(:_dump)
p outcome { Time.send(:_load, raw[0...-1]) }
p outcome { Time.utc(2000).send(:_dump, 1, 2) }
