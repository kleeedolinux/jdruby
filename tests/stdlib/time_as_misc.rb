# Time behaviours activesupport's time_with_zone/time_zone tests rely on (std12).
t = Time.utc(2000, 1, 1)
# (not covered: CRuby keeps the exact binary value of a Float addend below 1 ns,
# jdruby's TimeData is sec + nsec: time_with_zone_test xmlschema(12), 1 F)
p((t + 0.5).subsec)
# Time + non-numeric -> TypeError
p((t + Object.new rescue [$!.class, $!.message]))
p((t - Object.new rescue [$!.class, $!.message]))
# ENV["TZ"] changes take effect for later Time.local
old = ENV["TZ"]
ENV["TZ"] = "US/Eastern"
p Time.local(1999, 12, 31, 19).utc_offset
ENV["TZ"] = "UTC"
p Time.local(1999, 12, 31, 19).utc_offset
ENV["TZ"] = "Asia/Tokyo"
p Time.local(1999, 12, 31, 19).utc_offset, Time.now.utc_offset
ENV["TZ"] = old
# a timezone object: %Z asks zone.abbr(time), #zone returns the object
class Zone
  def initialize(n) = @n = n
  def utc_to_local(t) = t - 18000
  def local_to_utc(t) = t + 18000
  def abbr(t) = "EST"
  def to_s = @n
  def name = @n
end
z = Zone.new("America/Toronto")
tm = Time.new(2000, 1, 1, 1, in: z)
p tm.zone.equal?(z), tm.iso8601, tm.utc_offset, tm.strftime("%Z"), tm.isdst
class DZone < Zone
  def dst?(t) = true
  def abbr(t) = "EDT"
end
tm = Time.new(2000, 6, 1, 1, in: DZone.new("X"))
p tm.isdst, tm.dst?, tm.strftime("%Z %%Z %z")
# Duration-like object: not Numeric but responds to to_r via respond_to_missing? (AS Duration)
class Dur
  def initialize(v) = @v = v
  def respond_to_missing?(m, p = false) = @v.respond_to?(m, p)
  def method_missing(m, *a, &b) = @v.send(m, *a, &b)
end
p Time.utc(2000) + Dur.new(60)
