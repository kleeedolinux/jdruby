require "date"
require "time"

d = Date.new(2001, 2, 3)
p d, d.year, d.mon, d.mday, d.wday, d.yday, d.jd, d.mjd, d.ajd, d.cwyear, d.cweek, d.cwday, d.leap?, d.start
p d.to_s, d.inspect, d.iso8601, d.rfc3339, d.rfc2822, d.httpdate, d.jisx0301, d.asctime
p d + 30, d - 3, d >> 1, d << 13, d.next_day, d.prev_month, d.next_year(4), d - Date.new(2000, 1, 1)
p Date.new(2001, 1, 31) >> 1, Date.new(2000, 2, -1), Date.new(2001, -1, -1)
p Date.new(1582, 10, 4) + 1, Date.new(1582, 10, 15).jd, Date.new(1000, 1, 1).julian?, Date.new(1000, 1, 1, Date::GREGORIAN)
p Date.jd(2451944), Date.ordinal(2001, 34), Date.commercial(2001, 5, 6), Date.new(-100, 3, 1)
p Date.valid_date?(2001, 2, 29), Date.valid_date?(2000, 2, 29), Date.leap?(1900), Date.julian_leap?(1900)
p Date.valid_ordinal?(2001, 366), Date.valid_commercial?(2004, 53, 7)
begin
  Date.new(2001, 2, 29)
rescue Date::Error => e
  p [e.class, e.message]
end
p d <=> Date.new(2001, 2, 4), d == Date.new(2001, 2, 3), d === DateTime.new(2001, 2, 3, 12), d.eql?(d.dup)
p (d..(d + 3)).map(&:day), d.step(d + 6, 2).map(&:to_s), d.upto(d + 2).to_a.size, d.saturday?
p d.strftime("%Y %C %y %m %d %e %j %H:%M:%S %L %N %z %Z %a %A %b %B %h %u %w %U %W %V %G %g %s %Q")
p d.strftime("%F %T %D %R %r %c %x %X %v %+ %% %-d %_m %05Y %^a %#B %10A %-y %3N")
p Date.new(2024, 12, 30).cweek, Date.new(2024, 12, 30).cwyear, Date.new(2021, 1, 3).strftime("%G-W%V-%u %U %W")
h = { d => 1 }
p h[Date.new(2001, 2, 3)]

dt = DateTime.new(2001, 2, 3, 4, 5, 6, "+7")
p dt, dt.hour, dt.min, dt.sec, dt.offset, dt.zone, dt.to_s, dt.iso8601(3), dt.new_offset(0), dt.to_date
p dt + Rational(1, 2), dt - DateTime.new(2001, 2, 3, 0, 0, 0, "+7"), dt.strftime, dt.jd, dt.ajd
p DateTime.new(2001, 2, 3, 4, 5, 6.5).sec_fraction, DateTime.new(2001, 2, 3, 23, 59, 59, Rational(-5, 24)).httpdate
p DateTime.jd(2451944, 12), DateTime.new(2001, 2, 3, 24, 0, 0)

%w[2001-02-03 20010203 2001-02-03T04:05:06+07:00 3rd\ Feb\ 2001 Feb\ 3\ 2001 2/3/2001 3.2.2001 H13.02.03
   Sat\ Aug\ 28\ 02:55:50\ +09:00\ 1999 2001-W05-6 2001-034 Mon,\ 2\ Jan\ 2006\ 15:04:05\ GMT
   2006-01-02\ 15:04:05\ EST 10:20 12/25 01-02-03 2001-02-03T04:05:06.123Z 2011-10-05T22:26:12-04:00
   Tue\ May\ 31\ 2011 10pm May\ 2011 1999 20010203T040506 2001-02-03\ 04:05:06\ PM].each do |s|
  p [s, Date._parse(s)]
end
p Date.parse("2001-02-03"), Date.parse("3rd Feb 2001"), Date.parse("Feb 3"), DateTime.parse("2001-02-03T04:05:06+07:00")
p Date._strptime("2001-02-03", "%Y-%m-%d"), Date._strptime("2001-02-03 x", "%Y-%m-%d"), Date._strptime("x", "%Y")
p Date._strptime("03/Feb/2001:04:05:06 +0700", "%d/%b/%Y:%H:%M:%S %z"), Date._strptime("12:30 PM", "%I:%M %p")
p Date.strptime("2001-02-03", "%Y-%m-%d"), Date.strptime("2001 034", "%Y %j"), Date.strptime("03 Feb 01", "%d %b %y")
p DateTime.strptime("2001-02-03T04:05:06+07:00", "%Y-%m-%dT%H:%M:%S%z"), DateTime.strptime("1000000000", "%s")
p Date.iso8601("2001-02-03"), DateTime.iso8601("2001-02-03T04:05:06+07:00"), Date.rfc2822("Sat, 3 Feb 2001 00:00:00 +0000")
p Date.httpdate("Sat, 03 Feb 2001 00:00:00 GMT"), Date.jisx0301("H13.02.03"), Date.xmlschema("2001-02-03")
p Date._iso8601("2001-02-03T04:05:06Z"), Date._rfc3339("2001-02-03T04:05:06+07:00"), Date._httpdate("Sat, 03 Feb 2001 04:05:06 GMT")
begin
  Date.parse("garbage")
rescue Date::Error => e
  p [e.class, e.message]
end

t = Time.utc(2001, 2, 3, 4, 5, 6)
p t.to_date, t.to_datetime, Date.new(2001, 2, 3).to_time.year, dt.to_time.utc
p Time.parse("2001-02-03 04:05:06 UTC"), Time.parse("2001-02-03T04:05:06+07:00").utc_offset
p Time.iso8601("2001-02-03T04:05:06Z"), Time.xmlschema("2001-02-03T04:05:06.123+09:00").usec
p Time.rfc2822("Sat, 03 Feb 2001 04:05:06 +0000"), Time.httpdate("Sat, 03 Feb 2001 04:05:06 GMT")
p Time.strptime("2001-02-03 04:05:06 +0000", "%Y-%m-%d %H:%M:%S %z"), Time.strptime("1000000000", "%s").to_i
p t.iso8601, t.xmlschema(3), t.httpdate, t.rfc2822
p Time.parse("12:00", Time.utc(2001, 2, 3)).hour
p Marshal.load(Marshal.dump(d)), Marshal.load(Marshal.dump(dt))
p Date.today.is_a?(Date), DateTime.now.is_a?(DateTime), (Date.today - Date.today)
case d
in { year: 2001, month: m }
  p m
end
