# cpx: the two smallest call shapes, for reading tier-2 machine code:
#   JDRUBY_JIT_CALLS=50 JDRUBY_JIT_SYNC=1 JDRUBY_JIT_DUMP_OBJ=<dir> jdruby bench/cpx_shape2.rb
class Shape2
  def initialize
    @v = "abc"
    @t = self
  end

  def zz_builtin(v)
    v.frozen?
  end

  def zz_ruby(v)
    @t.zz_builtin(v)
  end

  def zz_ivar
    @v
  end
end
s = Shape2.new
x = "q"
i = 0
while i < 300_000
  s.zz_ruby(x)
  s.zz_ivar
  i += 1
end
