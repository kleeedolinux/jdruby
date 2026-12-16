re = %r{\A(/g|/o)/(bundler/)?gems/([^/]+)-([\w.]+)/(.*)}
s = "/g/gems/as-8.1/lib/x.rb:2:in 'f'"
r = s.sub(re, '\3 (\4) \5')
p r, $~[3], $~.string, $~.string.frozen?, $~.string.equal?(s)
s2 = "nomatch"
r2 = s2.sub(re, 'x')
p r2, r2.equal?(s2), $~
p "aXbXc".sub(/X/) { $~.pre_match + "!" }
p "aXbXc".gsub(/X/) { |m| m.downcase + $~.post_match }
p "aaa".gsub(/a*/, "-"), "abc".gsub(//, "."), "héllo wörld".gsub(/ö|é/, "o")
f = "frozen x".freeze
p f.sub(/x/, "y"), $~.string.equal?(f)
p "abc".sub(/(?<n>b)/, '[\k<n>]'), "abc".sub(/b/, "b" => "B")
t = +"mutable abc"
t.sub(/abc/) { t << "!"; "Z" } rescue p $!.class
p t
p "x-y".sub!(/z/, ""), "x-y".sub!(/-/, "+")
"q".sub(/q/, "w"); p $~[0]
"q".sub(/nope/, "w"); p $~
long = "a" * 600 + "B" + "c" * 600
p long.sub(/B/, "-").size, $~.pre_match.size
m = /(a)(b)(c)(d)(e)(?<f>f)?(g)?/.match("xabcdefz")
p m.captures, m[6], m.begin(5), m.dup[4], m.offset(3), m.pre_match, m.post_match, m.values_at(1, 7), m.size
m2 = /(a)(b)(c)(d)/.match("abcd"); p m2.to_a, m2.named_captures, m2 == m2.dup
"abcdefgh".scan(/(a)(b)(c)(d)(e)/) { p $~[5] }
p "abcdefgh".gsub(/(.)(.)(.)(.)/) { $4 + $1 }
