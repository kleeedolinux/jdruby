# Hash#dup / #clone / #replace keep contents, order, defaults and compare_by_identity
class SubH < Hash; end
h = {b: 2, a: 1, "s" => 3}
d = h.dup
p d, d.equal?(h), d.keys
s = SubH[1, 2, 3, 4].dup
p s.class, s
big = (1..1000).to_h { [_1, _1 * 2] }
bd = big.dup
p bd.size, bd[777], bd.keys.first(3), bd.keys.last
dp = Hash.new { |hh, k| k * 3 }
dp[:x] = 1
p dp.dup[5], dp.dup.default_proc.nil?
df = Hash.new(9)
p df.dup[:nope]
id = {}.compare_by_identity
k1 = "k"; k2 = "k".dup
id[k1] = 1; id[k2] = 2
p id.dup.size, id.dup.compare_by_identity?, id.dup[k1]
r = {z: 0}
r.replace(h)
p r, r.keys
r2 = {}.compare_by_identity
r2.replace({"a" => 1, "a".dup => 2})
p r2.size, r2.compare_by_identity?
r3 = {q: 1}
r3.replace(id)
p r3.size, r3.compare_by_identity?
x = {a: 1}
p x.replace(x).equal?(x), x
f = {a: 1}.freeze
p (f.dup[:b] = 2)
p({a: 1}.clone(freeze: true).frozen?)
