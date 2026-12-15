a, b = 1
p [a, b]
a, b = [1, 2], 3
p [a, b]
a, = [9, 8]
p a
*a = 1, 2
p a
a = *nil
p a
a = *1
p a
a = 1, 2
p a
a, (b, *c), d = 1, [2, 3, 4], 5
p [a, b, c, d]
a, *b, c = 1
p [a, b, c]
o = Struct.new(:x, :y).new
o.x, o.y = 1, 2
p o.to_a
h = {}
h[:a], h[:b] = :x, :y
p h
@a, $b, C1 = 1, 2, 3
p [@a, $b, C1]
class Tconv
  def to_ary = [7, 8]
end
q, w = Tconv.new
p [q, w]
class Nconv
  def to_ary = nil
end
n = Nconv.new
q, w = n
p [q.class, w]
x, y = "str"
p [x, y]
x, y = { k: 1 }
p [x, y]
arr = [1, 2, 3]
arr[0], arr[1], arr[2] = arr[2], arr[0], arr[1]
p arr
i = 0
i, arr[i] = 1, :set
p [i, arr]
def multi = [1, [2, 3]]
m1, (m2, m3) = multi
p [m1, m2, m3]
r = (a, b = 3, 4)
p r
p((a, b = [5, 6]))
first, second = "a b".split
p [first, second]
k, v = { z: 1 }.first
p [k, v]
x = y = 5
p [x, y]
x, y = y, x + y
p [x, y]
s1, s2 = *"one", "two"
p [s1, s2]
a, b, c = *[1, 2], *[3]
p [a, b, c]
nested = [[1, 2], [3, 4]]
nested.each { |(p1, p2)| print p1 + p2, " " }
puts
(aa, bb), cc = [1, 2], 3
p [aa, bb, cc]
for f1, f2 in { a: 1, b: 2 }
  print f1, f2
end
puts
lam = ->((u, v), w) { [u, v, w] }
p lam.([1, 2], 3)
