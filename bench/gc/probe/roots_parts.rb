# string_build.rb split into parts (ARGV[0] = 1..4) to see which one drives
# the roots phase (JDRUBY_GC_STATS=1).
part = ARGV[0].to_i
s = +""
400_000.times { |i| s << "item " << i.to_s << "\n" } if part >= 3
if part == 2
  t = 0
  200_000.times { |i| t += "abc#{i}def#{i * 2}".size }
end
parts = s.split("\n") if part >= 3
u = parts.map { |l| l.upcase }.join(",").size if part == 4
p part
