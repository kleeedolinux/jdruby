# String#crypt (crypt(3)): result, errors, salt #to_str
p "secret".crypt("aa"), "secret".crypt("aa").encoding, "x".crypt("$6$salt")
p(("a".crypt("a") rescue $!), ("a\0".crypt("aa") rescue $!), (1.then { "a".crypt(1) } rescue $!.class))
o = Object.new; def o.to_str = "ab"; p "z".crypt(o)
