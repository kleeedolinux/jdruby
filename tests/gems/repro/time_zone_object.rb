# Time with a timezone object (ActiveSupport::TimeZone) + Time.local isdst form.
# Needs GEM_HOME. CRuby:
# "2005-10-30 00:00:00.99 -0400" / ActiveSupport::TimeZone / "2005-01-30 00:00:00.99 -0500"
# 5400 / 9000 / "2005-10-30 02:00:00 -0500"
ENV["TZ"] = "US/Eastern"
require "active_support"
require "active_support/time"
Time.zone = "US/Eastern"
t = Time.new(2005, 10, 30, 0, 0, 0.99r, Time.zone) + 0
p t.inspect
p t.zone.class
p t.change(month: 1).inspect
p Time.local(0, 30, 1, 30, 10, 2005, 0, 0, true, ENV["TZ"]).seconds_since_midnight.to_i
p Time.local(0, 30, 1, 30, 10, 2005, 0, 0, false, ENV["TZ"]).seconds_since_midnight.to_i
p Time.new(2005, 10, 30, 0, 0, 0, Time.zone).change(hour: 2).inspect
