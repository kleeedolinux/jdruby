# Method#arity / Proc#arity with optional keywords: -(required + 1)
def a(m, category: nil) = 1
def b(m, category:) = 1
def c(m, **kw) = 1
def d(category: nil) = 1
def e(m, n = 1, k: 2) = 1
o = Object.new
def o.warn(m, category: nil) = 1
p method(:a).arity, method(:b).arity, method(:c).arity, method(:d).arity, method(:e).arity
p o.method(:warn).arity
p ->(x, y: 1) {}.arity, proc { |x, y: 1| }.arity, ->(x, y:) {}.arity
