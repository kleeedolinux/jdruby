def m1(a, b = a * 2, *r, c, d:, e: d + 1, **k, &blk) = [a, b, r, c, d, e, k, blk&.call]
p m1(1, 2, d: 3)
p m1(1, 2, 3, 4, 5, d: 0, z: 9) { :b }
def fwd(...) = m1(...)
p fwd(1, 9, d: 1)
def fwd2(x, ...) = m1(x, ...)
p fwd2(5, 6, d: 7)
def anon_rest(*) = m1(*, d: 0)
p anon_rest(1, 2)
def anon_kw(**) = m1(1, 2, **)
p anon_kw(d: 4)
def anon_blk(&) = [1, 2].map(&)
p anon_blk { _1 * 3 }
def opt(a, b = a + 1, c = 3) = [a, b, c]
p opt(1), opt(1, 2)
def kwonly(a:, b: 2) = [a, b]
p kwonly(a: 1), kwonly(b: 3, a: 4)
begin
  kwonly
rescue ArgumentError => e
  p e.message
end
begin
  kwonly(a: 1, c: 2)
rescue ArgumentError => e
  p e.message
end
begin
  m1
rescue ArgumentError => e
  p e.message
end
h = { d: 5 }
p m1(1, 2, **h)
def last_hash(a, b = {}) = [a, b]
p last_hash(1, x: 2)
def splat_kw(*a, **k) = [a, k]
p splat_kw(1, { x: 1 }), splat_kw(1, x: 1), splat_kw(*[1, 2], **{})
def nokw(a, **nil) = a
begin
  nokw(1, z: 1)
rescue ArgumentError => e
  p e.message
end
def mblk = yield(1, 2)
p mblk { |a| a }, mblk { |a, b, c| [a, b, c] }, mblk { |*a| a }, mblk { |a, (b, c)| [a, b] }
pr = proc { |a, b = 5, *c, d:  1| [a, b, c, d] }
p pr.call(1), pr.call([1, 2, 3, 4]), pr.(1, 2, d: 3), pr[9]
l = ->(a, b = 2) { [a, b] }
p l.(1), l[1, 3], l.arity, pr.arity, proc { |*a| }.arity, ->(*a, b) {}.arity
def ret_multi = return 1, 2
p ret_multi
def endless(x) = x + 1
p endless 4
def self.sing = :singleton
p sing
p method(:m1).arity, method(:kwonly).arity
def q? = true
def b! = :bang
p q?, b!
def setter=(v)
  @set = v
end
self.setter = 5
p @set
def dflt(a, b = a.size) = b
p dflt("abc")
def blkarg(&b) = b
p blkarg.nil?, blkarg {}.lambda?
def yielder
  return :noblk unless block_given?
  yield
end
p yielder, yielder { :blk }
p [[1, [2, 3]]].map { |a, (b, c)| a + b + c }
p({ a: 1 }.map { |k, v| [k, v] })
def many(a, b, c) = a + b + c
args = [1, 2, 3]
p many(*args), many(1, *[2, 3])
