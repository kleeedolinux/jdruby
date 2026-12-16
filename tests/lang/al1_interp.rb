s1 = :abc; s2 = :"héllo"; s3 = :"a b"
p "#{s1}-#{s2}-#{s3}", "#{s1}".encoding, "#{s2}".encoding, "x#{s1}".encoding, "#{s1}#{1}".frozen?
p "é#{s1}", "#{s1}é".encoding
class Symbol; alias_method :old_to_s, :to_s; def to_s = "SYM(" + old_to_s + ")"; end
p "#{:zz}"
class Symbol; alias_method :to_s, :old_to_s; end
p "#{:zz}"
big = "x" * 2000 + "é"
a = String.new(big); a << "!"; p a.size, big.size, a.encoding, a[-2..]
b = String.new(big); big[0] = "Y"; p b[0], big[0]
class SB < String; def initialize(s = "") = super; end
c = SB.new(big); p c.class, c.size, c.frozen?, (c.upcase!; c[1]), big[1]
fz = ("q" * 900).freeze; d = String.new(fz); d.replace("z"); p d, fz.size
e = String.new(big, encoding: "BINARY"); p e.encoding, e.bytesize, big.encoding
f = String.new(big, capacity: 10); p f.size
g = +""; g.send(:initialize, big); p g.size
