# Time.local follows ENV["TZ"] changes (ActiveSupport with_env_tz)
def with_tz(z)
  old = ENV["TZ"]
  ENV["TZ"] = z
  yield
ensure
  ENV["TZ"] = old
end
ENV.delete("TZ")
p with_tz("US/Eastern") { Time.local(1999, 12, 31, 19).utc_offset }
p with_tz("US/Eastern") { t = Time.local(1999, 12, 31, 19); [t.zone, t.hour] }
ENV["TZ"] = "UTC"
p Time.local(1999, 12, 31, 19).utc_offset
p with_tz("US/Eastern") { Time.local(1999, 12, 31, 19).utc_offset }
p with_tz("Europe/Berlin") { Time.at(0).utc_offset }
p with_tz("Asia/Tokyo") { Time.now.utc_offset }
p Time.local(2000, 1, 1).utc_offset
u = Time.utc(2000, 1, 1)
l = u.getlocal(-18000)
p with_tz("US/Eastern") { Time.local(1999, 12, 31, 19) == l }
