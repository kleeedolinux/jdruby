# ruby2_keywords through super/zsuper, send, define_method, method_missing, Method#call,
# Proc#call, instance_exec, empty keyword splat, dup. Compare with the reference.
def kw(*a, **k) = [a, k]
def r2(*a) = a
ruby2_keywords :r2
f = Hash.method(:ruby2_keywords_hash?)

class B; def m(*a, **k) = [a, k]; end
class S < B
  ruby2_keywords def m(*a) = super
end
class S2 < B
  ruby2_keywords def m(*a) = super(*a)
end
p S.new.m(1, x: 2), S2.new.m(1, x: 2)

o = Object.new
def o.t(*a) = kw(*a)
o.singleton_class.send(:ruby2_keywords, :t)
p o.t(1, y: 3), o.send(:t, 1, y: 3), o.public_send(:t, y: 4), o.__send__(:t, z: 5)
p o.method(:t).call(1, q: 1), o.method(:t).to_proc.call(w: 2)

class D
  define_method(:dm) { |*a| a }
  ruby2_keywords :dm
  def method_missing(n, *a) = [n, f2(*a)]
  ruby2_keywords :method_missing
  def f2(*a, **k) = [a, k]
  def respond_to_missing?(*) = true
end
p f.(D.new.dm(a: 1).last), D.new.zz(1, k: 2)

pr = proc { |*a| a }
pr.ruby2_keywords
p f.(pr.call(a: 1).last), f.(pr.(1, b: 2).last), f.(instance_exec(c: 3, &pr).last)

h = r2(**{})
p h, r2(**{a: 1}).map { |x| f.(x) }
m = r2(a: 1).last
p f.(m), f.(m.dup), f.(m.clone), f.(m.merge(b: 1)), f.(Hash[m]), f.(m.to_h)
p kw(*[m]), kw(*[1, m]), kw(*[m, 1])
def plain(x) = x
y = plain(*[m]); p f.(y), y.equal?(m)
def fwd(...) = kw(...)
p fwd(1, a: 2)
def nest(*a) = r2(*a)
ruby2_keywords :nest
p f.(nest(a: 1).last)
e = r2(*[Hash.ruby2_keywords_hash({})])
p e
$VERBOSE = false
def w1(a) = a
def w2(*a, **k) = a
ruby2_keywords :w1, :w2
$VERBOSE = true
begin; ruby2_keywords :w1; rescue => ex; p ex.class; end
begin; ruby2_keywords :nope; rescue NameError => ex; p ex.class; end
