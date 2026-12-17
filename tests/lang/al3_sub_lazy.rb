# al3: sub/gsub on frozen receivers and String patterns that do not occur
s = "abc".freeze
p s.gsub(/x/) { "y" }, $~
p s.gsub(/b/) { "y" }, $~.string.equal?(s), $~[0], $~.pre_match
p s.sub(/b/, "x"), $~.string.equal?(s), $~.string.frozen?, $~.string
p s.gsub(/b/, "b" => "q"), $~.string.equal?(s)
p s.sub(/z/, "x"), $~
p s.gsub(/[ac]/) { |m| m.upcase + $~.pre_match }, $~.string.equal?(s)
"zz" =~ /z/
p s.sub("q", "r"), $~
"zz" =~ /z/
p s.sub("b", "r"), $~.class, $~[0], $~.pre_match
p s.gsub("q") { "r" }, $~
p s.gsub("c") { |m| $~.post_match + m * 2 }, $~[0]
t = +"hello world"
p t.sub("zzz", ""), $~, t.sub("world", ""), $~&.[](0)
p t.gsub("o", "0"), $~[0], t.sub!("q", ""), t.gsub!("q", ""), t
u = "a-b".freeze
p u.gsub(/[^a-z]/) { |c| "%%%02X" % c.ord }.force_encoding(Encoding::US_ASCII)
p u.gsub(/[^a-z-]/) { |c| "x" }, u.gsub(/[^a-z-]/) { |c| "x" }.frozen?, u.gsub(/[^a-z-]/) { |c| "x" }.equal?(u)
p u.sub("", "^"), u.gsub("", "."), $~
p "é".freeze.gsub(/x/) { 1 }, "é".freeze.sub("x", "y").encoding
# al3: MatchData of a String pattern (md_for_str: pattern read from the subject)
v = +"a.b.c"
v.sub(".", "-")
p $~.regexp, $~.inspect, $~[0], $~.pre_match, $~.names, $~.regexp.source
v.gsub("b") { $~.regexp }
p $~.regexp, $~.begin(0), ("x.y".sub(".") { $~.regexp.match?("q.r") })
m1 = ("ab".sub("b", "c"); $~); m2 = ("ab".sub("b", "c"); $~)
p m1.regexp == m2.regexp, m1.string == m2.string
"héllo".sub("é", "e"); p $~.regexp, $~.regexp.encoding, $~.pre_match
