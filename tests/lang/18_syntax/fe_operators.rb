p 7 / 2, -7 / 2, 7 % 3, -7 % 3, 7.fdiv(2), 2**10, 2**-1, 7.divmod(-2), 10.0 % 3
p 1 <=> 2, "a" <=> "b", [1, 2] <=> [1, 3], nil <=> 1
p 1 == 1.0, 1.eql?(1.0), 1.equal?(1), "a" === "a", Integer === 3, (1..3) === 2, /a/ === "cat"
p !true, (not false), true && false, true || false, (true and nil), (nil or 2), true ^ true
p 5 & 3, 5 | 3, 5 ^ 3, ~5, 1 << 3, -16 >> 2
p -2.abs, +3, -(-3), 2 + 3 * 4 ** 2 / 8 - 1
x = 5
p x > 3 ? :big : :small, (x if x.odd?), (x unless x.odd?)
p "a" + "b", "ab" * 3, [1] + [2], [1, 2, 2] - [2], [1, 2] & [2, 3], [1] | [2], [[1, 2]] * ","
p "abc" =~ /b/, $~[0], "abc" !~ /z/
p 1.between?(0, 2), 5.clamp(1, 3), 3.14.floor, -3.7.truncate, 3.7.ceil
class V
  attr_reader :v
  def initialize(v) = @v = v
  def +(o) = V.new(v + o.v)
  def -@ = V.new(-v)
  def +@ = self
  def !() = :custom_not
  def ==(o) = o.is_a?(V) && v == o.v
  def <=>(o) = v <=> o.v
  include Comparable
  def [](i) = v * i
  def []=(i, x)
    @v = i * x
  end
  def call(*a) = [:called, a]
  def to_proc = proc { |q| q * v }
  def coerce(n) = [V.new(n), self]
  def ~ = :tilde
  def =~(o) = :match_op
  def `(s) = "bt:#{s}"
end
a, b = V.new(1), V.new(2)
p (a + b).v, (-a).v, (+a).v, !a, a == V.new(1), a != b, a < b, [b, a].max.v, a[5]
a[2] = 3
p a.v, a.(1, 2), [1, 2].map(&V.new(3)), ~a, a =~ 1
p (1 + V.new(4)).v rescue p $!.class
p 1.+(2), 3.send(:*, 4), [1, 2].sum.-(1)
p 10.0 / 0, -10.0 / 0, (0.0 / 0).nan?
begin
  1 / 0
rescue ZeroDivisionError => e
  p e.message
end
p 2**100 / 2**99, (2**64).class, 12345678901234567890 % 97
p 0.1 + 0.2, 1.1 * 3, 1e-9.to_s, 100.0.to_i, 1.23.round(1), 1234.5678.round(-2), 15.round(-1)
p 3.zero?, 0.zero?, 5.pred, 5.succ, 10.gcd(4), 10.lcm(4), 255.to_s(2), "ff".hex, "11".to_i(2)
p((x > 1) && (x < 10), x.positive?, (-x).negative?)
y = nil
p y.to_a, y.to_s, y.inspect, y & true, y | 1
