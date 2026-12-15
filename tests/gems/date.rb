gem "date"
require "date"
d = Date.new(2024, 2, 28)
p (d + 1).to_s, (d >> 1).to_s, d.strftime("%A %j"), Date.parse("2024-03-01").yday, DateTime.new(2024, 1, 1, 10, 0, 0).iso8601
