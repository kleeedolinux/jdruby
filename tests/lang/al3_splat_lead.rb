# al3: calls with positional args before a splat / `...` (lead + splat operand form)
def m(*a, **k, &b) = [a, k, b&.call]
def p2(a, b = :d, *r) = [a, b, r]
def kwo(a, k: 0) = [a, k]
x = [1, 2]
p m(0, *x)
p m(0, 9, *x)
p m(0, *nil)
p m(0, *[])
p m(0, *x, k: 1)
p m(0, *x, **{})
h = { z: 1 }
p m(0, *x, **h)
e = {}
p m(0, *x, **e)
p m(0, *x) { :blk }
pr = proc { :pr }
p m(0, *x, &pr)
p m(0, *x, &nil)
p m(0, *x, &:to_s) rescue p $!.class
o = Object.new
def o.to_a = [:ta, :tb]
p m(0, *o)
q = Object.new
p m(0, *q)[0].size, m(0, *q)[0][1].equal?(q)
p m(0, *1..3)
p m(0, *"str")
p m(0, *{ a: 1 })
p p2(0, *x), p2(0, *[]), p2(0, *[1, 2, 3, 4])
p((kwo(0, *[1, 2]) rescue $!.message))
p((p2(*[]) rescue $!.message))
# ruby2_keywords hash as the last splat element
def r2(*a) = a
class << self
  ruby2_keywords def fw(*a) = m(0, *a)
  ruby2_keywords def fw2(*a) = kwo(0, *a)
end
p fw(1, k: 2), fw(1, { k: 2 }), fw2(k: 3)
# evaluation order: the operand is read once at its position
log = []
y = [1]
p m((log << :a; 0), *(log << :x; y), **(log << :h; {}))
p log
z = [1, 2]
p m(0, *z, k: (z << 3; 1))
p z
w = [1]
p m(0, *w, &(w << 2; pr))
p w
# side-effecting to_a: called once, before the keyword values
cnt = 0
s = Object.new
s.define_singleton_method(:to_a) { cnt += 1; [cnt] }
p m(0, *s, k: cnt)
p cnt
# send family / method_missing / respond_to
class C
  def t(a, *r, k: nil) = [a, r, k]
  private def pv(*a) = a
  def method_missing(n, *a, **kw, &b) = n == :ghost ? [n, a, kw] : super
  def respond_to_missing?(n, p = false) = n == :ghost || super
  def go(*args, **kw, &blk) = [send(:t, *args, **kw, &blk), __send__(:t, 1, *args), public_send(:t, 2, *args, **kw)]
  def gp(*a) = pv(0, *a)
  def gg(*a, **kw) = ghost(0, *a, **kw)
end
c = C.new
p c.go(5, 6, k: 7), c.go(5), c.gp(1, 2), c.gg(1, q: 2), c.gg
p((c.public_send(:pv, 1, *x) rescue $!.class))
p c&.t(1, *x), nil&.t(1, *x)
p c.send(:t, *x, k: 1), c.send(*[:t, 1])
# `...` forwarding with lead arguments
class F
  def tgt(*a, **k, &b) = [a, k, b ? b.call : nil]
  def f1(...) = tgt(:lead, ...)
  def f2(...) = tgt(:l1, :l2, ...)
  def f3(...) = send(:tgt, ...)
  def f4(...) = public_send(:tgt, :x, ...)
  def f5(a, ...) = tgt(a, ...)
end
f = F.new
p f.f1, f.f1(1), f.f1(1, k: 2), f.f1(1) { :b }, f.f2(*x, k: 1, &pr), f.f3(3), f.f4(4, **h), f.f5(1, 2, j: 3)
# arity errors through the lead form
def two(a, b) = [a, b]
p((two(1, *[2, 3]) rescue $!.message))
p two(1, *[2])
# a lead arg that is itself an Array is passed as one argument
p m([1], *x), m([1], *[[2]])
def ret_rest(*a) = a
r = ret_rest(0, *x)
r << :mut
p x, r
# instance_exec / define_method targets
o2 = Object.new
o2.define_singleton_method(:dm) { |*a, **k| [a, k] }
p o2.dm(0, *x), o2.dm(0, *x, **h)
p [[1, 2]].map { |v| m(0, *v) }
p Struct.new(:a, :b, :c).new(0, *x)
p [3, 1, 2].max(*[2]), "%s-%s" % [*x], [0].push(*x), [0].push(1, *x)
p Hash[*[[:a, 1]].flatten], Array.new(2, *[nil])
p((Hash[*[[:a, 1]]] rescue $!.class))
p format("%d %d %d", 0, *x)
