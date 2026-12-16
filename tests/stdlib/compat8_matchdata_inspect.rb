# MatchData#inspect for String patterns (CRuby 4.0.9)
p "abcb".match("b")
puts "abcb".match("bc").inspect
"x-y".sub("-") { p $~ }
"aXa".gsub("X") { p $~ }
p "abc".match(/(b)(?<n>c)?/) rescue p $!
p "abc".match(/b(c)/)
p "héllo".match("é")
p "abc".byteindex("b")
"q.r".scan(".") { p $~ }
p "a+b".partition("+")
p $~
