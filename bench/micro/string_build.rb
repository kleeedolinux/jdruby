s = +""
400_000.times { |i| s << "item " << i.to_s << "\n" }
t = 0
200_000.times { |i| t += "abc#{i}def#{i * 2}".size }
parts = s.split("\n")
u = parts.map { |l| l.upcase }.join(",").size
p s.size, t, parts.size, u, s.count("1")
