f = Hash.method(:ruby2_keywords_hash?)
f1 = -> *a { a.last }
f1.ruby2_keywords
f2 = f1.dup
p f.(f1.call(1, a: 1)), f.(f2.call(1, a: 1))
f3 = -> *a { a.last }
f4 = f3.dup
f3.ruby2_keywords
p f.(f3.call(1, a: 1)), f.(f4.call(1, a: 1))
