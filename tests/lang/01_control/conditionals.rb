x = 5
if x > 3 then puts "big" else puts "small" end
puts "five" if x == 5
puts "not six" unless x == 6
r = if x < 3 then :a elsif x < 6 then :b else :c end
p r
p(x > 3 ? "y" : "n")
p (x > 3 and x < 10), (x > 3 && nil), (nil || :d), (false or nil), (not true)
v = case x
    when 1..3 then "low"
    when 4, 5 then "mid"
    else "high"
    end
p v
case "hello"
when /^h/ then puts "starts with h"
end
case 5
when Integer then puts "int"
end
case
when x > 10 then puts "gt"
when x > 1 then puts "gt1"
end
p (if false then 1 end), (case 1 when 2 then 3 end)
a = nil
a ||= 10
a &&= a + 1
a += 1
p a
b = [nil, false, 0, "", [], {}].map { |e| e ? 1 : 0 }
p b
p 0 ? :truthy : :falsy
