def r(*a) = a
def m(*a) = (a << 9; a)
def kw(a, *r, k: 1, **o) = [a, r, k, o]
def opt(a, b = 2, *r, c) = [a, b, r, c]
big = (1..100).to_a
x = r(*big)
x[0] = :z
p big[0], x[0], x.size
y = m(*big)
p big.size, y.size, y.last
p kw(*big[0, 3], k: 5, j: 6)
p kw(*[1, 2, {k: 3}])
p opt(*[1, 2])
p opt(*[1, 2, 3, 4, 5])
h = {k: 7}
p kw(1, *big[0, 2], **h)
s = r(*big)
big << 101
p s.size, big.size
p r(*nil), r(*1..3)
pr = proc { |a, *b| [a, b] }
p pr.call(*big[0, 4]), pr.call(big[0, 3])
p [[1, 2, 3]].map { |a, *b| b }
class TA; def to_a = [7, 8]; end
class TB; def to_a = raise("boom"); end
class TC; def to_a = 5; end
p r(*TA.new), r(*Object.new).map(&:class), r(*{a: 1}), r(*"s")
begin; r(*TB.new); rescue => e; p e.message; end
begin; r(*TC.new); rescue TypeError => e; p e.message; end
q = [1, 2]; z = r(*q); z << 3; p q, z
p [[1, 2]].map { |w| r(*w) { } }
def kk(*a, **o) = [a, o]
p kk(*[1, {x: 1}]), kk(*[{y: 2}])
