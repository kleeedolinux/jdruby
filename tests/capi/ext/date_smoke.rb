require "date"

p Date.respond_to?(:_parse)
d = Date.new(2024, 2, 28)
p d, d + 1, d + 2, d >> 1, d << 12, d.leap?, d.yday, d.cwday, d.cweek, d.jd, d.mjd
p d.strftime("%Y-%m-%d %A %j %U %a %b"), d.to_s, d.iso8601
p Date.parse("2001-02-03"), Date.parse("Jan 5 1999"), Date.strptime("03/04/2005", "%m/%d/%Y")
p Date.valid_date?(2023, 2, 29), Date.valid_date?(2024, 2, 29)
p (Date.new(2024, 3, 1) - Date.new(2024, 1, 1)).to_i
p Date.new(2024, 1, 1).upto(Date.new(2024, 1, 5)).map(&:day)
dt = DateTime.new(2020, 5, 6, 7, 8, 9)
p dt, dt.hour, dt.minute, dt.second, dt.to_s, dt.strftime("%H:%M:%S")
p Date._parse("2010-10-10T10:10:10+09:00")
p Date.new(2000, 1, 1) <=> Date.new(2000, 1, 2), Date.new(2000, 1, 1) == Date.new(2000, 1, 1)
p Date.gregorian_leap?(1900), Date.julian_leap?(1900)
p Date.new(1582, 10, 15) - 1
p Date.jd(2451545), Date.ordinal(2024, 60), Date.commercial(2024, 1, 1)
p Marshal.load(Marshal.dump(d)) == d
h = { d => 1 }
p h[Date.new(2024, 2, 28)]
begin
  Date.new(2023, 2, 30)
rescue => e
  p e.class
end
