# yj9: typed objects with inline payloads (Time, Rational, Complex, Method,
# MatchData, Struct, Data, Enumerator): values, dup/clone, Marshal, GC.
t = Time.at(1_700_000_000, 123_456_789, :nsec).utc
p [t.year, t.nsec, t.utc?, t.dup == t, t.clone.frozen?, t.dup.equal?(t)]
l = Time.at(1_700_000_000).localtime("+09:00")
p [l.utc_offset, l.hour, l.dup.utc_offset, l.zone]
z = Time.at(1_700_000_000, in: "UTC")
p [z.zone, z.dup.zone, Marshal.load(Marshal.dump(t)).usec]
ENV["TZ"] = "Europe/Berlin"
lt = Time.local(2024, 7, 1, 12)
p [lt.zone, lt.utc_offset, lt.dup.zone, (lt + 86_400 * 180).zone]
ENV["TZ"] = "UTC"
p [lt.zone, lt.utc_offset]
r = Rational(3, 4)
p [r, r + Rational(1, 4), r * 2, r.numerator, r.denominator, r.dup.equal?(r), r.frozen?]
br = Rational(2**80 + 1, 3)
p [br, br.numerator.class, br * 3, Marshal.load(Marshal.dump(br)) == br, -br, br.abs]
p [Rational("0.75"), 1.5.to_r, 3.quo(7), Rational(5, 1) ** 2, Rational(1, 3).round(2)]
c = Complex(1, 2)
p [c, c * c, c.dup.equal?(c), Complex(Rational(1, 2), 3.0), Marshal.load(Marshal.dump(c)) == c]
m = 1.method(:+)
p [m.call(2), m.dup.call(3), m.clone.owner, m.unbind.bind(5).call(1), m.arity, m.name]
um = Integer.instance_method(:to_s)
p [um.bind_call(255, 16), um.dup.name]
md = /(\d+)-(?<w>\w+)/.match("ab 12-cd ef")
p [md[0], md[1], md[:w], md.pre_match, md.post_match, md.begin(0), md.names, md.dup[0], md.captures]
S = Struct.new(:a, :b)
s = S.new(1, [2])
s2 = s.dup
s2.a = 9
p [s, s2, s.to_a, s == S.new(1, [2]), Marshal.load(Marshal.dump(s)), s.hash == S.new(1, [2]).hash]
D = Data.define(:x, :y)
d = D.new(x: 1, y: "y")
p [d, d.with(y: 2), d.dup == d, Marshal.load(Marshal.dump(d)) == d]
e = [1, 2, 3].each
p [e.next, e.next, e.size, [4, 5].each_with_index.to_a, e.with_index(1).to_a]
# GC pressure: many short-lived and some kept
keep = []
20_000.times do |i|
  tt = Time.at(i)
  rr = Rational(i, 7)
  keep << [tt, rr, Complex(i, 1), i.method(:to_s)] if i % 1000 == 0
  "x#{i}y" =~ /(\d+)/
  keep << $~ if i % 2500 == 0
end
GC.start
p keep.size, keep[3].map(&:to_s), keep.select { |x| x.is_a?(MatchData) }.map { |x| x[1] }
p ObjectSpace.each_object(Time).first.is_a?(Time)
require "objspace"
p ObjectSpace.memsize_of(Time.now).is_a?(Integer)
# MatchData with many groups (out-of-line spans), names, dup, String patterns
m5 = /(?<a>a)(b)?(c)(?<d>d)(e)(f)/.match("xabcdefy") rescue (m5 = /(a)(b)?(c)(d)(e)(f)/.match("xacdefy"))
m6 = /(a)(b)?(c)(d)(e)(f)(g)/.match("xacdefgy")
p [m6.to_a, m6.captures, m6.offset(4), m6.dup.to_a, m6.size, m6.values_at(1, 2, 7), m6.begin(7)]
mn = /(?<x>\d)(?<y>\d)(?<z>\d)(?<w>\d)/.match("a1234b")
p [mn[:x], mn["w"], mn.named_captures, mn.names, mn.deconstruct_keys([:y]), mn.dup.named_captures]
p "a-b-c".sub("-", "+"), "a-b-c".gsub("-") { $~[0] * 2 }, "a.b".index(".")
big = ("abc " * 400).dup
mb = big.match(/(c) (a)/)
big[0] = "Z"
p [mb.pre_match.size, mb.string[0], big[0], mb.string.frozen?, mb[1]]
p "k1=v1;k2=v2".scan(/(\w)(\d)=(\w)(\d)/), "2024-01-02".match(/(\d+)-(\d+)-(\d+)/).captures.map(&:to_i)
p ($~ if "zz" =~ /(z)(z)(z)?(z)?/).to_a
GC.start
p [m6[7], mn[:z], mb[2]]
a = ((1..10) % 2)
[:dup, :clone].each { |m| begin; a.send(m); rescue => e; p [m, e.class, e.message]; end }
"xabcy".sub("abc") {}; p $~
p Marshal.load(Marshal.dump(Time.at(0, 123456789, :nsec))).nsec
