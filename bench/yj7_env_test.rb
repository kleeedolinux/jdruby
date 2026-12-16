# yj7: frame-resident Envs (JDRUBY_STACK_ENV). Every case prints; output must equal CRuby.

def t1
  x = 1
  [1, 2].each { |i| x += i }
  x
end
p t1

# materialised mid-activation: later writes by the method are seen by the binding
def t2
  x = 1
  b = nil
  [1].each { b = binding }
  x = 5
  [b.local_variable_get(:x), (b.local_variable_set(:x, 9); x)]
end
p t2

# lambda made inside a block after the block already wrote the captured var
def t3
  acc = 0
  ls = []
  [1, 2, 3].each do |i|
    acc += i
    ls << -> { acc += 100 } if i == 2
    acc += 10
  end
  ls[0].call
  acc += 1000
  [acc, ls[0].call]
end
p t3

# nested blocks with own envs, inner escape
def t4
  a = 1
  r = []
  [10, 20].each do |i|
    b = i
    [1].each do |j|
      c = j
      r << proc { a + b + c }
      a += 1
    end
    b += 5
  end
  a += 100
  r.map(&:call)
end
p t4

# escape during the block, writes from the frame and the escaped proc interleave
def t5
  x = 0
  pr = nil
  [1, 2, 3].each do |i|
    pr ||= proc { x += 1000 }
    x += i
    pr.call
  end
  x
end
p t5

# local_variable_set / eval through a block's binding
# (send(:binding) is not seen by the lowering: y stays in a register, differs from CRuby before yj7 too)
def t6
  y = 1
  [1].each { binding.local_variable_set(:y, 42); eval("y += 1") }
  y
end
p t6

# break / next / return through frames with stack envs
def t7
  z = 0
  r = [1, 2, 3, 4].each do |i|
    z += i
    next if i == 1
    break z * 10 if i == 3
  end
  [r, z]
end
p t7
def t8
  w = 1
  [1, 2].each { |i| w += i; return w if i == 2 }
  :no
end
p t8

# exceptions out of a block
def t9
  q = 0
  begin
    [1, 2].each { |i| q += i; raise "boom" if i == 2 }
  rescue => e
    [q, e.message]
  end
end
p t9

# GC while a frame env holds the only references
def t10
  s = "str" * 3
  arr = []
  [1, 2, 3].each do |i|
    arr << (s + i.to_s)
    GC.start if i == 2
  end
  [s, arr]
end
p t10

# Enumerator#next and fibers (the block escapes)
def t11
  k = 0
  e = Enumerator.new { |y| 3.times { |i| k += 1; y << i + k } }
  [e.next, e.next, k]
end
p t11
def t12
  m = 1
  f = Fiber.new { [1, 2].each { |i| m += i; Fiber.yield m } ; m }
  [f.resume, f.resume, f.resume, m]
end
p t12

# define_method / instance_exec / closures stored in ivars, globals, constants
class C13
  def initialize
    n = 7
    [1].each { @pr = -> { n += 1 } }
    n += 1
  end
  def call = @pr.call
end
c = C13.new
p [c.call, c.call]
def t14
  g = 3
  [1].each { $yj7_g = proc { g } }
  g = 4
  $yj7_g.call
end
p t14
def t15
  v = 5
  o = Object.new
  [1].each { o.define_singleton_method(:get) { v } }
  v = 6
  [o.get, o.instance_exec { v + 1 }]
end
p t15

# recursion: each activation its own frame env
def t16(n)
  acc = n
  [1].each { acc += t16(n - 1) if n > 0 }
  acc
end
p t16(30)

# deep lexical chain: escape from depth 3 copies the whole chain
def t17
  a = 1
  [1].map do
    b = 2
    [1].map do
      c = 3
      [1].map do
        d = 4
        bb = binding
        a += 10
        [bb.local_variable_get(:a), bb.eval("a + b + c + d")]
      end
    end
  end
end
p t17

# many iterations: memory per call
def t18
  s = 0
  100_000.times { |i| [i].each { |j| s += j } }
  s
end
p t18
