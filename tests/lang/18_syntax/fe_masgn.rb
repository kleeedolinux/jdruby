$log = []
def t(x) = ($log << x; x)

class Box
  def initialize = @h = {}
  def [](k) = @h[k]
  def []=(k, v)
    $log << [:set, k, v]
    @h[k] = v
  end
  attr_reader :w
  def w=(v)
    $log << [:w=, v]
    @w = v
  end
end

a = [1, 2, 3]
a[0], a[2] = a[2], a[0]
p a
x, y = 1, 2
x, y = y, x
p [x, y]
r = (q1, q2 = 5, 6)
p r, q1, q2
p((m, n = 1, 2, 3))
p m, n
m, n, o = 7, 8
p [m, n, o]

b = Box.new
t(b)[t(:k)], t(b).w = t(1), t(2)
$log.map! { |e| Box === e ? :box : e }
p $log
$log.clear
(c, d), e = [1, 2], 3
p [c, d, e]
f, *g = 1, 2, 3
p f, g
*h, i = 1, 2, 3
p h, i
j, (k, *l), z = 1, [2, 3, 4], 5
p [j, k, l, z]
s = "x"
s1, s2 = s, s
s1 << "y"
p s2
def ret = (u, v = 1, 2)
p ret
w = [0]
w[0], w2 = 9
p w, w2
v1, v2 = *[1, 2], 3
p [v1, v2]
p((aa, bb = nil))
