# obj2: MatchData subject sharing (make_md) semantics vs CRuby.
s = "a,b;c".freeze
m = s.match(/;/)
p m.string.equal?(s), m.string.frozen?, m.pre_match, m.post_match
t = +"x1y22z"
m2 = t.match(/\d+/)
t << "!"
p m2.string, m2.string.frozen?, m2.string.equal?(t), m2[0]
p "a1b2c3".split(/\d/), "a, b,c".split(/,\s*/, 2), "abc".split(//)
r = "hello world".gsub(/o/) { $~.string.frozen?.to_s + $~.pre_match.size.to_s }
p r
u = "aXbXc"
p u.gsub(/X/) { |x| $~.string.equal?(u).to_s }, u.sub(/X/, "-"), u.scan(/[a-z]/)
big = ("word " * 4000)
p big.split(/ /).size, big.frozen?
class MyS < String; end
ms = MyS.new("q1w").freeze
p ms.match(/\d/).string.class, ms.match(/\d/).string.equal?(ms)
p Regexp.new("a" * 50).source.size, (/x#{1}y/ =~ "zx1y")
GC.start
p :ok
