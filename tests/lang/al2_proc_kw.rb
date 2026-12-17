pr = proc { |a, k: 1| [a, k] }
la = lambda { |a, k:| [a, k] }
pl = proc { |*a| a }
lp = lambda { |*a, **o| [a, o] }
p pr.call(1, k: 2), pr.(1, k: 3), pr[1, k: 4], pr.yield(1, k: 5)
p la.call(1, k: 2), la.(1, k: 3)
p pl.call(1, k: 2), pl.(k: 2, j: 3)
p lp.call(1, k: 2)
p((proc { |h| h }).call(k: 1))
h = { k: 7 }
p pr.call(1, **h), pl.call(**h), pl.call(**{})
begin
  la.call(1, z: 2)
rescue ArgumentError => e
  p e.message
end
begin
  la.call(1)
rescue ArgumentError => e
  p e.message
end
begin
  (lambda { |x| x }).call(k: 1).then { p _1 }
rescue ArgumentError => e
  p e.message
end
class D
  define_method(:dm) { |x, k: 1| [x, k] }
  define_method(:dr) { |*a| a }
  define_method(:dl, &lambda { |x, **o| [x, o] })
  define_method(:dn) { |x| x }
  define_method(:sym, &:itself.to_proc) rescue nil
end
d = D.new
p d.dm(1, k: 2), d.dr(1, k: 2), d.dl(1, k: 2, j: 3), d.dm(2)
begin
  d.dn(1, k: 2)
rescue ArgumentError => e
  p e.message
end
p d.dn(k: 2)
begin
  d.dm(1, z: 2)
rescue ArgumentError => e
  p e.message
end
p d.send(:dm, 1, k: 9), d.public_send(:dr, k: 1)
p pr.curry.call(1), method(:p).to_proc.call(1, k: 2)
p (pr === 5)
m = d.method(:dm)
p m.call(3, k: 4), m.to_proc.call(5, k: 6)
p [1, 2].map { |x| pr.call(x, k: x) }
class S2; def kw(a, k: 1) = [a, k]; def h(*a) = a; def method_missing(n, *a, **k) = [n, a, k]; def respond_to_missing?(*) = true; private def pv(k:) = k; end
s2 = S2.new
p s2.send(:kw, 1, k: 2), s2.__send__(:kw, 1, k: 3), s2.public_send(:kw, 1, k: 4)
p s2.send(:h, k: 2), s2.public_send(:h, 1, k: 2), s2.send(:pv, k: 5)
p s2.send(:ghost, 1, k: 2), s2.public_send(:ghost, k: 3)
begin; s2.send(k: 1); rescue TypeError => e; p e.message; end
begin; s2.public_send(:pv, k: 1); rescue NoMethodError => e; p e.message[0, 30], e.args; end
p 5.send(:round, half: :even), 2.5.public_send(:round, half: :up)
