class O
  attr_accessor :v
  def initialize = @v = nil
end
$log = []
def t(x) = ($log << x; x)
a = nil
a ||= 1; a ||= 2; p a
a &&= a + 10; p a
a += 1; a -= 2; a *= 3; a /= 2; a **= 2; a %= 7; p a
b = 0b1100
b |= 1; b &= 0b1011; b ^= 0b11; b <<= 2; b >>= 1; p b
@i = nil
@i ||= [1]; @i <<= 2
@i += [3]; p @i
$g ||= "g"; $g += "h"; p $g
class K
  @@c = nil
  def self.go
    @@c ||= 5
    @@c += 1
  end
end
p K.go, K.go
C1 ||= 7
p C1
module M; end
M::X ||= 3
M::X ||= 4
p M::X
o = O.new
t(o).v ||= t(1)
t(o).v ||= t(2)
t(o).v += t(3)
p o.v, $log.map { |x| O === x ? :o : x }
$log.clear
h = Hash.new(0)
h[t(:a)] += t(1)
h[:a] += 1
h[:b] ||= 9
h[:b] &&= h[:b] * 2
p h, $log
arr = [1, 2, 3]
arr[t(0)] += 10
arr[-1] *= 2
arr[1..1] = [7, 7]
p arr
s = +"ab"
s *= 2
p s
x = nil
p(x&.v)
y = o
y&.v = 42
p o.v
nn = nil
nn&.v += 1
p nn
p((o.v ||= 0), (o.v &&= nil), o.v)
z = [nil]
z[0] ||= :set
p z
str = "abc"
str[1] = "ZZ"
p str
hh = {}
hh.store(:k, (hh[:k] || 0) + 1)
p hh
