def kw(a, k: 1, j: 2) = [a, k, j]
def req(a, k:, j: 5) = [a, k, j]
def kr(a, k: 1, **o) = [a, k, o]
def pos(a, b = nil) = [a, b]
def rest(*a) = a
def nokw(a, **nil) = a
def opt_rest(a, b = 2, *r, c, k: 0) = [a, b, r, c, k]
def mm_host = nil
p kw(1, k: 3), kw(1, j: 4, k: 5), kw(0)
p req(1, k: 2), req(1, j: 9, k: 8)
begin; req(1, j: 3); rescue ArgumentError => e; p e.message; end
begin; kw(1, z: 3); rescue ArgumentError => e; p e.message; end
begin; kw(1, z: 3, y: 4); rescue ArgumentError => e; p e.message; end
begin; kw(k: 3); rescue ArgumentError => e; p e.message; end
begin; req(); rescue ArgumentError => e; p e.message; end
p kr(1, k: 2, z: 3, y: 4), kr(1, z: 9)
p pos(1, k: 2), pos(k: 2)
p rest(1, k: 2), rest(k: 1, j: 2)
begin; nokw(1, k: 2); rescue ArgumentError => e; p e.message; end
p opt_rest(1, 2, 3, 4, k: 5), opt_rest(1, 9, k: 5)
class C
  def initialize(a, k: 0) = (@v = [a, k])
  attr_reader :v
  def method_missing(n, *a, **k, &b) = n.to_s.start_with?("g") ? [n, a, k] : super
  def respond_to_missing?(n, p = false) = n.to_s.start_with?("g") || super
  define_method(:dm) { |a, k: 1| [a, k] }
  def self.cm(x, y: 1) = [x, y]
  def to_s = "C!"
end
c = C.new(1, k: 2)
p c.v, c.ghost(1, k: 2), c.dm(3, k: 4), C.cm(1, y: 2)
begin; c.zork(1, k: 2); rescue NoMethodError => e; p e.message, e.name; end
p c.send(:dm, 1, k: 2), c.public_send(:dm, 5, k: 6), c.method(:dm).call(7, k: 8)
pr = proc { |a, k: 1| [a, k] }
la = ->(a, k:) { [a, k] }
p pr.call(1, k: 2), la.(1, k: 3), la.call(2, k: 4)
def yl = yield(1, k: 2)
p yl { |a, k: 0| [a, k] }, yl { |*a| a }, yl { |a, **o| [a, o] }
h = { a: 1 }
p h.merge(b: 2), h.fetch(:a), [3, 1, 2].sort_by { -_1 }
p format("%<x>s-%<y>s", x: 1, y: 2)
p Struct.new(:a, :b, keyword_init: true).new(a: 1, b: 2).to_a
class P
  def m(a, k: 1) = [a, k]
end
class Q < P
  def m(a, k: 9) = super
  def n(a, k: 9) = method(:m).super_method.call(a, k: k)
end
p Q.new.m(1, k: 2), Q.new.m(3), Q.new.n(5, k: 6)
o = Object.new
def o.kw(a, k: 1) = [a, k]
p o.kw(1, k: 2), o&.kw(3, k: 4)
p [1, 2].each_slice(1).map { |x| kw(x[0], k: x[0] * 2) }
def deep(n, k: 0) = n == 0 ? k : deep(n - 1, k: k + 1)
p deep(50, k: 1)
def blk_kw(&b) = b.call(1, k: 2)
p blk_kw { |a, k:| a + k }
def kwr_only(**o) = o
p kwr_only(a: 1, "b": 2), kwr_only
x = kwr_only(a: 1); x[:z] = 1; p kwr_only(a: 1)
p send(:kw, 1, k: 7)
p __send__(:kw, 1, j: 8)
GC.start
p kw(*[1], k: 2), kw(1, **{ k: 3 }), kw(1, k: 1, **{ j: 2 })
class R2
  def tgt(a, k: 0) = [a, k]
  def r2(*a) = tgt(*a)
  ruby2_keywords(:r2)
  def r3(*a) = tgt(*a)
end
p R2.new.r2(1, k: 4)
begin; p R2.new.r3(1, k: 4); rescue ArgumentError => e; p e.message; end
def many(a:, b:, c:, d:, e:, f:, g:, h:, i:) = [a, b, c, d, e, f, g, h, i].sum
p many(a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8, i: 9)
def ev = eval("kw(1, k: 11)")
p ev, binding.eval("kw(2, j: 12)")
p 5.then { kw(_1, k: 13) }
def take_h(h) = (h[:mut] = 1; h)
def take_o(**o) = (o[:mut] = 1; o)
def take_k(k: 0, **o) = [k, o]
oh = { k: 5, z: 6 }
p take_h(**oh), oh, take_o(**oh), oh, take_k(**oh), oh
eh = {}
p take_k(**eh), rest(**eh), pos(1, **eh), kw(1, **eh)
nh = nil
p take_k(**nh), rest(**nh), kw(2, **nh)
class TH; def to_hash = { k: 42 }; end
th1 = TH.new
p take_k(**th1), kw(1, **th1), rest(**th1)
bad = 5
begin; kw(1, **bad); rescue TypeError => e; p e.message; end
dh = Hash.new { |hh, k| 99 }; dh[:j] = 3
p kw(1, **dh), take_o(**dh).default_proc.class
ih = {}.compare_by_identity; ih[:k] = 8
p kw(1, **ih), take_o(**ih).compare_by_identity?
sh = { "s" => 1, k: 2 }
p take_k(**sh), rest(**sh)
begin; kw(1, **sh); rescue ArgumentError => e; p e.message; end
def rk(**nil) = 1
p rk(**eh)
begin; rk(**oh); rescue ArgumentError => e; p e.message; end
p [1].map { |x| take_k(**oh) }
p 3.send(:+, **eh, &nil) rescue p $!.class
p String.new(**eh), "x".center(5, **eh) rescue p $!
def m3(*a, **k, &b) = [a, k, b&.call]
xs = [1, 2]; ke = {}; kn = { z: 1 }; bp = proc { 9 }; bn = nil
p m3(:x, *xs, **ke, &bn), m3(:x, *xs, **kn, &bp), m3(*xs, **kn), m3(*[], **ke)
p send(:m3, :y, *xs, **kn, &bp), [3].map { |q| m3(q, *xs, **ke, &bp) }
def m4(a, b = 0, *r, k: 7, &blk) = [a, b, r, k]
p m4(*xs, **kn.merge(k: 1).reject { |kk, _| kk == :z }), m4(1, *xs, **{ k: 3 })
hk = { k: 5 }; p m4(*xs, **hk), m4(1, **hk, &bp)
