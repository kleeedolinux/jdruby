# yj8: (...) forwarding semantics (== CRuby) with the shared empty */** and direct passing.
class T
  def m(*a, **k, &b) = [a, k, b&.call]
  def push_kw(**k) = (k[:x] = 1; k)
  def req(a, b = 2) = [a, b]
  def kwonly(k: 0) = k
  def mut(*a) = (a << :added; a)
end
class F
  def initialize = @t = T.new
  def m(...) = @t.m(...)
  def lead(...) = @t.m(:lead, ...)
  def twice(...) = [@t.push_kw(...), @t.push_kw(...)]
  def req(...) = @t.req(...)
  def kwonly(...) = @t.kwonly(...)
  def mut(...) = [@t.mut(...), @t.mut(...)]
  def sup(...) = S.new.s(...)
  def ary(...) = [].push(...)
  def h(...) = Hash.new.merge!(...)
end
class S0; def s(*a, **k) = [:s0, a, k]; end
class S < S0; def s(...) = super; end
class S2 < S0; def s(...) = super(...); end
f = F.new
p f.m, f.m(1), f.m(1, 2, k: 3), f.m(k: 1) { :blk }, f.m(*[1, 2], **{ z: 9 })
p f.lead, f.lead(1, a: 2)
p f.twice, f.twice(y: 2)
p f.req(1), f.req(1, 3)
begin; f.req; rescue ArgumentError => e; p e.message; end
p f.kwonly, f.kwonly(k: 5)
begin; f.kwonly(1); rescue ArgumentError => e; p e.message; end
p f.mut, f.mut(1)
p f.sup, f.sup(1, q: 2), S2.new.s(3, w: 4)
p f.ary, f.ary(1, 2)
p f.h({ a: 1 }), f.h
h = { a: 1 }
p f.m(**h), h
p f.m(h), f.m({}), f.m(**{})
def r2k_target(*a) = a
ruby2_keywords def r2k(*a) = F.new.m(*a)
p r2k(1, k: 2)
class Sp
  def t(*a, **k) = [a, k]
  def lead(m, *args, **kw) = t(m, *args, **kw)
  def lead2(m, *args) = [1].map { t(m, *args) }.first
  def reass(m, *args) = (args = [9]; t(m, *args))
  def mut(m, *args) = (r = t(m, *args); args << 5; [r, t(m, *args)])
  def attr(*args) = (self[0] = *args)
  def []=(i, v)
    @v = v
  end
  def bind(*args) = (binding.local_variable_set(:args, [7]); t(0, *args))
end
sp = Sp.new
p sp.lead(:x), sp.lead(:x, 1, 2, k: 3), sp.lead2(:y, 4), sp.reass(:z, 1), sp.mut(:m, 1)
a = [1, 2]; r = sp.attr(*a); p r, r.equal?(a)
p sp.bind(1)
p :ok
