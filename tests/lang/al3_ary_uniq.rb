# al3: Array set operations with String elements (internal tables store them as is)
a = ["a", +"b", "a", "c".dup, "b"]
u = a.uniq
p u, u.map(&:frozen?), u[1].equal?(a[1])
b = a.dup
p b.uniq!, b, b.uniq!
p a | ["z", "a"], (a | ["z"]).last.frozen?
p a & ["b", "q"], a - ["a"], (a - ["a"]).first.equal?(a[1])
big = (1..40).map { |i| "s#{i % 25}" }
p big.uniq.size, (big - ["s1"]).size, (big & big.first(30)).size, (big | big).size
k = +"key"
x = [k, "key", "other"]
p x.uniq { |s| s.upcase }, x.uniq.size
k << "!"
p x.uniq
p [[1, "a"], [1, "a"]].uniq, [1.0, 1, "1"].uniq, [:a, "a", :a].uniq
e = "e".encode("UTF-16LE")
p ["e", e, "e"].uniq.size
p ["x", "x".b, "x".force_encoding("US-ASCII")].uniq.size
