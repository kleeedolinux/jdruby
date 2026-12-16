# Time + ActiveSupport::Duration (std12's time.rs change, checked inside ActiveSupport)
require "active_support"
require "active_support/core_ext"
t = Time.utc(2024, 1, 31, 12, 0, 0)
p t + 1.day
p t + 1.month
p t - 2.hours
p (t + 1.5.days).iso8601
p t.advance(months: 1, days: 2)
p (t + 3.seconds).sec
p Time.at(0).utc + 1.year
p (Date.new(2024, 2, 28) + 1.day).to_s
p 1.day.from_now.class
p (t.in_time_zone("Tokyo") + 1.week).to_s
p (t + ActiveSupport::Duration.build(90)).min
