# al3: $~ / $_ per frame (stored directly until $_ is used)
def m1(s) = (s =~ /(b)/; [$~ && $~[0], $1, Regexp.last_match(1)])
p m1("abc"), m1("xyz"), $~
def m2
  "abc" =~ /b/
  r = [$~[0]]
  "zzz" =~ /b/
  r << $~
  "abc" =~ /(c)/
  r << $1
  [1].each { r << $~[0]; "q" =~ /q/ }
  r << $~[0]
  r
end
p m2, $~
def m3
  $_ = "line"
  "abc" =~ /a/
  [$_, $~[0], ($_ = nil), $~[0]]
end
p m3
def m4
  "abc" =~ /a/
  $_ = "x"
  [$~[0], $_]
end
p m4
def m5 = ("abc".sub(/b/) { $~[0].upcase }; [$~[0], $~.pre_match])
p m5
def m6
  b = binding
  "hello" =~ /l+/
  [eval("$~[0]", b), b.eval("$~.pre_match")]
end
p m6
def m7
  "abc".match?(/b/)
  a = $~
  "abc".match(/c/)
  [a, $~[0]]
end
p m7
"top" =~ /o/
p $~[0], $~.pre_match, $~.post_match
t = Thread.new { "thr" =~ /h/; $~[0] }.value
p t, $~[0]
def m8 = ("a1b2".scan(/\d/) { }; $~[0])
p m8
def m9
  pr = proc { "pq" =~ /q/ }
  pr.call
  $~[0]
end
p m9
def m10
  $~ = nil
  [$~, ("x" =~ /x/), $~[0]]
end
p m10
def m12
  $~ = "str"
rescue TypeError => e
  e.class
end
p m12
def m13
  "ab" =~ /a/
  $~ = $~
  $~[0]
end
p m13
