# Time.new argument coercion (time.c): month #to_str, sec #to_int, utc_offset
# #to_int / #to_str, nil year TypeError, a String of just the year
m = Object.new
def m.to_str = "12"
p Time.new(2008, m, 1, 0, 0, 0, "+00:00")
s = Object.new
def s.to_int = 7
p Time.new(2008, 1, 1, 0, 0, s, "+00:00").sec
o = Object.new
def o.to_int = 123
p Time.new(2000, 1, 1, 0, 0, 0, o).utc_offset
z = Object.new
def z.to_str = "+05:30"
p Time.new(2000, 1, 1, 0, 0, 0, z).utc_offset
begin
  Time.new(nil)
rescue TypeError => e
  p e.message
end
p Time.new("2000", in: "+09:00")
p Time.new("1999", in: "UTC").yday
begin
  Time.new("2000-12-25", in: "UTC")
rescue ArgumentError => e
  p e.message
end
