# cg28: String#sub/gsub with String patterns set $~ (MatchData built without a
# Regexp, MatchData#regexp lazily), Regexp matching via the reused region.
s = "a.b.c/a.b"
p s.sub("a.b", "X"), $~.to_a, $~.pre_match, $~.post_match, $~.begin(0), $~.regexp
p s.gsub("a.b", "Y"), $~[0], $~.offset(0), $~.regexp, $~.regexp.source
p s.sub("a.b") { |m| [m, $~[0], $~.begin(0)].inspect }
p s.gsub(".") { $~.begin(0).to_s }
p s.sub("zz", "q"), $~
p "héllo wörld".sub("wö", "WO"), $~.begin(0), $~.byteoffset(0), $~.regexp
p "x+y".gsub("+") { $~.regexp.match?("+") }
p "abc".sub("b", "[\\0]"), "abc".gsub("", "-")
m = nil; "aXbXc".gsub("X") { m = $~; "_" }; p m.captures, m.names, m.size, m.string, m.string.frozen?
p (/(\d+)-(\d+)/ =~ "tel 12-34"), $1, $2, $~.pre_match
p "foo bar baz".scan(/\w+/), "a1b22c333".gsub(/\d+/) { |d| d.size.to_s }
p "2024-01-02".match(/(?<y>\d+)-(?<m>\d+)/)[:m], $~.named_captures
r = /é/; p r =~ "café", r.encoding, /a/.encoding, /あ/.encoding, Regexp.new("x".b).encoding
p "a\xffb".b.sub(/\xff/n, "!"), ("ab" =~ /(?=b)/)
1000.times { |i| "line #{i} /app/views/x" =~ %r{/app/views/} or raise }
p "ok"
f = "frozen a.b.c".freeze; p f.sub("a.b", "Q"), $~.string.equal?(f), f.gsub(/(?<x>\w)\./, "\k<x>!"), $~[:x]
"zz" =~ /z/; p /a/.match?("cat"), $~[0], "cat".match?(/t\z/), $~[0], "cat".match?("q"), /a/.match?("xa", 1), /a/.match?("xa", 2)
p "tree".sub(/e+/) { $~[0].upcase }, "tree".gsub(/e/, "e" => "3"), "ab".sub("a", "a" => "1")
