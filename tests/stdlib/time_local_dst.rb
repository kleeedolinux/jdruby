# Time.local around DST transitions (activesupport time_ext_test) and Time.new(String, precision:)
ENV["TZ"] = "US/Eastern"
a = Time.local(2005, 10, 30, 0, 59, 59) + 1   # 01:00 EDT
b = Time.local(2005, 10, 30, 1, 0, 0)         # ambiguous: CRuby picks 01:00 EST
p a.utc_offset, b.utc_offset, a < b
g = Time.local(2006, 4, 2, 2)                  # skipped hour -> 03:00 EDT
p g.hour, g.utc_offset, g.dst?, g == Time.local(2006, 4, 2, 3)
p Time.local(2006, 4, 2, 2, 30).strftime("%H:%M %z"), Time.local(2006, 7, 1, 12).utc_offset
p Time.new("2000-12-31 23:59:59.56789", precision: 3).nsec, Time.new("2000-12-31 23:59:59.567").nsec
p Time.new("2000-12-31 23:59:59.567") == Time.new("2000-12-31 23:59:59.56789", precision: 3)
p Time.new("2000-01-01 00:00:00.123456789123").nsec
