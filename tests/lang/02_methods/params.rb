def a(x, y = 2, *rest, z, k: 1, r:, **opts, &blk)
  [x, y, rest, z, k, r, opts, blk ? blk.call : nil]
end
p a(1, 9, r: 0)
p a(1, 2, 3, r: 0)
p a(1, 2, 3, 4, 5, r: 0, k: 7, q: 8) { :blk }
def b(*) = c(*)
def c(*args) = args
p b(1, 2)
def d(...) = e(...)
def e(x, y: 0) = [x, y]
p d(1, y: 2)
def f(a, (b, c), d) = [a, b, c, d]
p f(1, [2, 3], 4)
def g(h = {}) = h
p g(a: 1), g({b: 2}), g
def opt(a, b = a * 2, c = b + 1) = [a, b, c]
p opt(1), opt(1, 5), opt(1, 5, 0)
def kw(a:, b: a + 1) = [a, b]
p kw(a: 1), kw(b: 0, a: 5)
def sq(x) = x * x
p sq(4), method(:sq).arity, method(:a).arity, method(:c).arity, method(:opt).arity
p method(:a).parameters
def ret_multi = return 1, 2
p ret_multi
def implicit; 1; 2; end
p implicit
def bang!; :bang; end
def q?; true; end
def set=(v); @v = v; end
p bang!, q?, (self.set = 5)
h = {r: 1}
p a(1, 2, **h)
arr = [1, 2, 3]
p c(*arr, 4, *arr)
