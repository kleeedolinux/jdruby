a = "abc".match(/b/)
b = "abc".match(/b/)
p a == b, a.eql?(b), a == a, a == "x", a == nil
p "abc".match(/c/) == a, "xbc".match(/b/) == a, "abc".match(/b/i) == a
p "abc".sub("b") { $~ == "abc".match("b") }
p "abc".match("b") == "abc".match(/b/)
a = "abc".match(/b/)
b = "abc".match(/b/)
p a.hash == b.hash, {a => 1}[b], [a, b].uniq.size
p "abc".match(/b/i).hash == a.hash, "xbc".match(/b/).hash == a.hash
