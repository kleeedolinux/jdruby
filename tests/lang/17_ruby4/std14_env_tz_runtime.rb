# ENV["TZ"] changed at run time is honoured by Time.local / Time.now / localtime
def with_tz(z)
  old = ENV["TZ"]
  ENV["TZ"] = z
  yield
ensure
  ENV["TZ"] = old
end
ENV["TZ"] = "UTC"
p Time.local(1999, 12, 31, 19).utc_offset
p with_tz("US/Eastern") { Time.local(1999, 12, 31, 19).utc_offset }
p with_tz("America/New_York") { [Time.local(2000, 7, 1).utc_offset, Time.local(2000, 7, 1).zone] }
p with_tz("Europe/Berlin") { Time.at(0).localtime.utc_offset }
p with_tz("Asia/Tokyo") { Time.at(0).hour }
p Time.at(0).hour
# the offset is fixed when the Time is made, not when it is read
t = with_tz("US/Eastern") { Time.local(1999, 12, 31, 19) }
p [t.utc_offset, t.zone, t.hour, t.to_s, t.dst?]
u = with_tz("Asia/Tokyo") { Time.at(0) }
p [u.utc_offset, u.zone, u.hour, u.inspect]
v = with_tz("Europe/Berlin") { Time.now.localtime }
p v.utc_offset.between?(3600, 7200)
ENV.delete("TZ")
