a = "abc".match(/b/)
b = "abc".match(/b/)
p a == b, a.eql?(b), a == a, a == "x", a == nil
p "abc".match(/c/) == a, "xbc".match(/b/) == a, "abc".match(/b/i) == a
p "abc".sub("b") { $~ == "abc".match("b") }
p "abc".match("b") == "abc".match(/b/)
