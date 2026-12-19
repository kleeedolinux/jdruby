require "bigdecimal"
r = Rational(3, 7)
d = BigDecimal("1.25")
[Rational(9, 2), Complex(5), Complex(5, 1), Complex(5, 0.0), Complex(5.5, 0), 1.5].each do |n|
  result = r.coerce(n)
  p [result, result.map(&:class)]
end
begin
  r.coerce(d)
rescue => e
  p [e.class, e.message]
end
[:divmod, :%, :remainder, :<, :>, :<=, :>=, :<=>, :==].each do |op|
  p [op, (begin d.send(op, "1"); rescue => e; [e.class, e.message]; end)]
end
peer = Object.new
def peer.coerce(other) = [other.to_f, 2.0]
p [d < peer, d <=> peer, d.divmod(peer)]
def peer.coerce(other) = [other]
begin
  d <=> peer
rescue => e
  p [e.class, e.message]
end
