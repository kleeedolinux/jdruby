# activesupport "1604326192".to_time. CRuby (date + Time): parts then the error message
require "date"
h = Date._parse("1604326192", false)
p h
begin
  Time.new(*h.values_at(:year, :mon, :mday, :hour, :min, :sec).map { |x| x || 0 }, 0)
rescue ArgumentError => e
  p e.message
end
[[2000, 13, 1], [2000, 1, 32], [2000, 1, 1, 25], [2000, 1, 1, 0, 60], [2000, 2, 30], [2000, 0, 1]].each do |a|
  begin
    Time.new(*a)
    p [a, :ok]
  rescue ArgumentError => e
    p [a, e.message]
  end
  begin
    Time.utc(*a)
    p [a, :ok]
  rescue ArgumentError => e
    p [a, e.message]
  end
end
