# Method-entry assumptions (ADR-0003, assume.rs): compiled call sites that
# rely on "name M on class C still resolves to the cached entry" must see
# every definition change made while they run: mid loop, mid recursion,
# from a callee several frames down, via eval, define_method, alias,
# remove_method, undef_method, visibility, include/prepend/extend, a
# singleton method on a receiver whose class was plain, a subclass override
# added after the fact, and an operator restored to the builtin.

class Pt
  def initialize(v) = @v = v
  def val = @v
  def step(i) = i + 1
end

def redefine_step!(k)
  Pt.class_eval { define_method(:step) { |i| i + k } }
end

def down(n, &blk)
  n == 0 ? blk.call : down(n - 1, &blk)
end

# hot loop, redefinition from a callee 4 frames below, mid loop
def loop_steps(p, n, at)
  i = 0
  s = 0
  while i < n
    down(4) { redefine_step!(10) } if i == at
    s += p.step(i)
    i += 1
  end
  s
end
pt = Pt.new(1)
p loop_steps(pt, 5000, -1)
p loop_steps(pt, 5000, 2500)
p loop_steps(pt, 100, -1)

# recursion: redefinition in the middle of it, via eval
class Rec
  def f(n) = n
  def go(n, t)
    return f(n) if n < 2
    eval("class Rec; def f(n) = n * 100; end") if n == t
    go(n - 1, t) + go(n - 2, t)
  end
end
r = Rec.new
300.times { r.go(10, -1) }
p r.go(12, -1)
p r.go(12, 7)
p r.go(12, -1)

# alias / remove_method / undef_method mid loop
class Al
  def a = 1
  def b = 2
  def c = 3
end
def al_loop(o, n)
  i = 0
  s = 0
  while i < n
    case i
    when 1000 then Al.class_eval { alias_method :a, :b }
    when 2000 then Al.class_eval { def a = 7 }
    when 3000 then Al.class_eval { remove_method :a }
    end
    s += (o.respond_to?(:a) ? o.a : -1)
    i += 1
  end
  s
end
p al_loop(Al.new, 4000)
class Un
  def u = 1
end
def un_loop(o, n)
  i = 0
  s = 0
  while i < n
    Un.class_eval { undef_method :u } if i == 500
    begin
      s += o.u
    rescue NoMethodError
      s += 1000
    end
    i += 1
  end
  s
end
p un_loop(Un.new, 1000)

# visibility change mid loop
class Vis
  def v = 1
end
def vis_loop(o, n)
  i = 0
  s = 0
  while i < n
    Vis.class_eval { private :v } if i == 700
    begin
      s += o.v
    rescue NoMethodError
      s += 100
    end
    i += 1
  end
  s
end
p vis_loop(Vis.new, 1000)

# include / prepend / extend
module Pre
  def val = super * 1000
end
module Ext
  def val = -5
end
def val_loop(o, n, at, &blk)
  i = 0
  s = 0
  while i < n
    blk.call(o) if i == at
    s += o.val
    i += 1
  end
  s
end
p val_loop(Pt.new(2), 3000, 1500) { Pt.prepend(Pre) }
p val_loop(Pt.new(2), 3000, 1500) { |o| o.extend(Ext) }
# singleton method on a receiver whose class was plain
p val_loop(Pt.new(3), 3000, 1000) { |o| def o.val = 0 }

# subclass override after the fact
class Base
  def k = 1
end
class Sub < Base
end
def k_loop(o, n)
  i = 0
  s = 0
  while i < n
    Sub.class_eval { def k = 50 } if i == 1200
    s += o.k
    i += 1
  end
  s
end
p k_loop(Sub.new, 3000)

# operator restored to the builtin, then hot again
class Integer
  alias_method :__cg9_orig_mul, :*
end
def mul_loop(n)
  i = 0
  s = 0
  while i < n
    s += i * 2
    i += 1
  end
  s
end
p mul_loop(3000)
class Integer
  def *(o) = __cg9_orig_mul(o) + 1
end
p mul_loop(3000)
class Integer
  alias_method :*, :__cg9_orig_mul
end
p mul_loop(3000)
p 6 * 7
