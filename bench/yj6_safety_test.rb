# yj6: frame-block (stack proc) safety cases; output must equal CRuby.
$keep = []

# instance_exec / instance_eval / define_method receiving a frame block
class Box; def initialize; @v = 7; end; end
def via_iexec(&b) = Box.new.instance_exec(3, &b)
def via_ieval(&b) = Box.new.instance_eval(&b)
def via_defm(&b)
  Box.define_method(:yj6m, &b)
  Box.new.yj6m(2)
end
p via_iexec { |x| @v * x }
p via_ieval { @v + 1 }
p via_defm { |x| @v - x }
GC.start
p Box.new.yj6m(5)

# block_given? / Proc.new / proc / lambda without a literal
def bg = block_given?
def fwd(&b) = bg(&b)
p fwd {}, fwd
def keep_proc(&b) = ($keep << b; b)
def pass_on = keep_proc { |x| x + 100 }
pass_on
GC.start
p $keep.last.call(1)

# Method#to_proc / Symbol#to_proc passed down
def twice(x) = x * 2
def each_map(a, &b) = a.map(&b)
p each_map([1, 2], &method(:twice))
p each_map([1, 2], &:succ)

# binding of a frame block inside the callee
def bind_of(&b) = b.binding
x = 41
bd = bind_of { x }
GC.start
p bd.local_variable_get(:x) + 1

# fiber switching away while a frame block is live
f = Fiber.new do
  [1, 2, 3].each { |i| Fiber.yield i * 10 }
  :done
end
r = []
4.times { r << f.resume }
GC.start
p r

# enumerator (external iteration) over a method with a frame block
def gen
  return to_enum(:gen) unless block_given?
  3.times { |i| yield i }
end
e = gen
p [e.next, e.next, e.next]

# thread switching with live frame blocks
th = Thread.new { s = 0; 1000.times { |i| s += i; Thread.pass if i % 100 == 0 }; s }
s2 = 0; 1000.times { |i| s2 += i; Thread.pass if i % 100 == 0 }
p [th.value, s2]

# exception unwinding through frames with live frame blocks
def boom = [1].each { raise ArgumentError, "x" }
begin; [1].each { boom }; rescue => e2; p e2.message; end

# ObjectSpace.each_object(Proc) must not hand out frame blocks
def os_walk = [1].map { ObjectSpace.each_object(Proc).count { |pr| pr.respond_to?(:call) } >= 0 }
p os_walk

# full_env methods (binding / eval / zsuper in a block) receiving frame blocks
def fe_bind = binding
def fe_yield_eval = eval("yield 4")
def fe_bind_keep = ($bk = binding; yield 1)
class Base; def zs(a) = yield(a); end
class Der < Base; def zs(a) = [1].map { super }.first; end
p fe_yield_eval { |x| x * 3 }
p fe_bind_keep { |x| x + 1 }
GC.start
p $bk.eval("block_given?"), ($bk.eval("yield 9") rescue $!.class)
p Der.new.zs(5) { |x| x * 7 }
def fe_proc_new = eval("Proc.new")
pr = (fe_proc_new { 77 } rescue $!.class)
GC.start
p(pr.is_a?(Proc) ? pr.call : pr)

# lazy &blk env slot (binding-only capture): Proc#binding still sees the param
def lz_keep(&blk) = [1].map { |i| $lz = proc { i } ; blk.call(i) }
def lz_stack(&blk) = [1].each { |i| $lz2 = binding_of { i } ; blk.call(i) }
def binding_of(&b) = b.binding
def lz_noblk(&blk) = (proc { 1 }).binding
p lz_keep { |x| x + 1 }
GC.start
p $lz.binding.local_variable_get(:blk).call(10), $lz.binding.local_variable_defined?(:blk)
p lz_stack { |x| x * 3 }
GC.start
p $lz2.local_variable_get(:blk).call(4), $lz2.local_variable_get(:i)
p lz_noblk.local_variable_get(:blk)
p lz_keep(&:succ), $lz.binding.local_variable_get(:blk).call(1)
p $lz.binding.eval("blk.call(2)")
# lazy &blk named inside closures (LazyAttributeSet#fetch_value shape)
class Attr; def value(&b) = b ? b.call(:v) : :none; end
def lz_named(h, &block) = h.fetch(:k) { Attr.new.value(&block) }
def lz_named_keep(&block) = [1].map { $kb = block }.first
def lz_named_lambda(&block) = -> { [2].map { |i| block.call(i) } }
def lz_named_nested(&block) = [1].map { [2].map { |j| Attr.new.value(&block) } }
def lz_named_dm(&block) = (Attr.define_method(:lzdm) { block }; Attr.new.lzdm { :other })
p lz_named({}) { |x| [x, 1] }, lz_named({}), lz_named({ k: 3 }) { 0 }
p lz_named_keep { 42 }.class
GC.start
p $kb.call, lz_named_keep
l = lz_named_lambda { |i| i * 5 }
GC.start
p l.call, lz_named_nested { |x| x.to_s }
p lz_named_dm { :mine }.call, lz_named_dm.class
def lz_hot(&blk) = 3.times.map { |i| blk.call(i) }
p (1..2000).sum { lz_hot { |x| x }.sum }

# deopt while a frame block is live (tier 2: monkeypatch inside the block)
class Integer; def yj6v = 1; end
def hot(n) = n.times.sum { |i| i.yj6v }
t = 0
3000.times { t += hot(3) }
def deopt_now(&b) = [1, 2].map { |i| (Integer.class_eval { def yj6v = 2 } if i == 2); b.call(i) }
p t, deopt_now { |i| i.yj6v + hot(2) }
