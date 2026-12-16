# compat4: activesupport time_travel_test travel_to DateTime + 0.1.seconds with usec (repro)
require "active_support/all"
ENV["TZ"] = "US/Eastern"
d = 0.1.seconds
dt = DateTime.iso8601("2004-11-24T01:04:44.000-05:00") + d
p dt, dt.sec_fraction, dt.to_time.subsec
e = Time.new(2004, 11, 24, 1, 4, 44) + d
p e.subsec
n = dt.to_time
p Time.at(n.to_i, n.usec), Time.at(n.to_i, n.usec).subsec
x = n.change(usec: n.usec)
p x.subsec, x == e
p Time.at(n.to_r).subsec
