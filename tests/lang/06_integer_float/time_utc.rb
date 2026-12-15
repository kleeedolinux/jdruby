def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { t = Time.utc(2024, 2, 29, 13, 5, 9); [t.year, t.month, t.day, t.hour, t.min, t.sec, t.wday, t.yday, t.utc?, t.zone] }
t { t = Time.utc(2024, 2, 29, 13, 5, 9); [t.strftime("%Y-%m-%d %H:%M:%S"), t.strftime("%a %A %b %B %j %U %w %y %C"), t.strftime("%I:%M %p %l %-m/%-d %e"), t.strftime("%%|%n|%t|%s")] }
t { t = Time.utc(2024, 2, 29, 13, 5, 9); [t.to_a, t.inspect, t.to_s, t.to_i, t + 60, t - 86400, (t + 0.5).usec] }
t { [Time.utc(2024, 1, 1) <=> Time.utc(2024, 1, 2), Time.utc(2024, 3, 1) - Time.utc(2024, 2, 1), Time.at(0).utc.year, Time.at(86400 * 365).utc.year, Time.gm(2000, "feb", 3).month] }
t { [Time.utc(2024, 1, 1).monday?, Time.utc(2024, 1, 7).sunday?, Time.utc(2024, 12, 31).yday, Time.utc(2023, 12, 31).yday, Time.utc(1999, 12, 31, 23, 59, 59).strftime("%F %T")] }
t { [Time.utc(2024, 6, 15, 12, 0, 0).strftime("%Z %z %:z"), Time.at(1700000000).utc.to_s, Time.at(1.25).utc.nsec, Time.at(0).utc.round.to_i] }
t { [Time.utc(2024, 1, 15) == Time.utc(2024, 1, 15), Time.utc(2024, 1, 15).eql?(Time.utc(2024, 1, 15)), [Time.utc(2024, 2, 1), Time.utc(2023, 1, 1)].min.year, (Time.utc(2024, 1, 1)..Time.utc(2025, 1, 1)).cover?(Time.utc(2024, 6, 1))] }
t { Time.utc(2024, 13, 1) }
