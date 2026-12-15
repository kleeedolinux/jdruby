def f(*a, **k) = [a, k]
p f(1, a: 2), f({ a: 1 }), f(**{}), f(*[], **{}), f("a" => 1), f(1, "a" => 1, b: 2)
def g(a, b = {}, **k) = [a, b, k]
p g(1, { x: 1 }), g(1, x: 1), g(1, { x: 1 }, y: 2)
def h(a:, **) = a
p h(a: 1, z: 2)
def i(h) = h
p i(a: 1), i({ a: 1 }), i(**{ a: 1 })
def j(*, a: 0) = a
p j(1, 2, a: 3), j(a: 4)
def opt_then_kw(a = 1, b: 2) = [a, b]
p opt_then_kw, opt_then_kw(5), opt_then_kw(b: 6), opt_then_kw({ b: 7 })
def blk_kw = yield(a: 1, b: 2)
p blk_kw { |a:, b:| a + b }, blk_kw { |**kw| kw }, blk_kw { |h| h }
pr = proc { |a, b: 1| [a, b] }
p pr.call(1, b: 2), pr.call([1, 2])
def with_block_and_kw(x, k: 1, &b) = [x, k, b.call]
p with_block_and_kw(1, k: 2) { 3 }
hsh = { k: 5 }
p with_block_and_kw(0, **hsh) { :b }
def kw_default_ref(a, b: a * 2, c: b + 1) = [a, b, c]
p kw_default_ref(1), kw_default_ref(1, c: 0)
def ruby2_style(*args) = args
p ruby2_style(1, k: 2)
def sym_keys(**kw) = kw.keys.map(&:class)
p sym_keys(a: 1, "b": 2)
begin
  def strict(a:) = a
  strict(b: 1)
rescue ArgumentError => e
  p e.message
end
begin
  strict
rescue ArgumentError => e
  p e.message
end
begin
  def pos(a) = a
  pos(1, 2)
rescue ArgumentError => e
  p e.message
end
begin
  def nokwm(a) = a
  p nokwm(k: 1)
end
def all_kinds(a, b = 2, *c, d, e:, f: 6, **g, &h) = [a, b, c, d, e, f, g]
p all_kinds(1, 9, e: 5), all_kinds(1, 2, 3, 4, 5, e: 0, z: 1)
p method(:all_kinds).parameters.map(&:first)
