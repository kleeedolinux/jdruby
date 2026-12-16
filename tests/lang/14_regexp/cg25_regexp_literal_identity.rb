# cg25: identity of regexp literals (per site), in every tier (hot loop).
def a; /ab+c/; end
def b; /ab+c/; end
def i(x); /x#{x}y/; end

p a.equal?(a)            # same site, twice: same object
p a.equal?(b)            # same source, other site: distinct objects
p(/q/.equal?(/q/))       # two sites on one line
p a.frozen?
p a == b
r = []
30_000.times { r << a.object_id }
p r.uniq.size            # one object across interpreter and compiled tiers
s = []
30_000.times { |k| s << b.object_id if k % 1000 == 0 }
p s.uniq.size
p i(1).equal?(i(1))      # interpolated: a new Regexp each evaluation
p i(2).frozen?
p a.match?("abbbc"), b =~ "xxabc"
h = {}
[/z/, /z/, /z/].each { |x| h[x.object_id] = 1 }
p h.size
def m; [/k/, /k/]; end
x, y = m
p x.equal?(y), m[0].equal?(x), m[1].equal?(y)
