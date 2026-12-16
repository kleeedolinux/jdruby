# yj5: frame-allocated blocks, new receivers (widened builtin whitelist,
# `&blk` methods whose parameter does not escape, tier 2). Output must equal
# CRuby's; run with JDRUBY_STACK_PROC=1 (+ _CHECK=1, + GC_STRESS/VERIFY).
require "monitor"

def out(*a) = puts(a.map(&:inspect).join(" "))

# ---- &blk methods: non-escaping uses
def call_it(x, &blk) = blk.call(x)
def nil_test(&blk) = blk.nil? ? :none : blk.call(1)
def truthy(&b)
  if b then b.call(2) else :no end
end
def fwd(&b) = [1, 2, 3].map(&b)
def fwd2(&b) = call_it(5, &b)
def yields_too(&b)
  r = yield 3
  [r, b.call(4)]
end
def moved(&b)
  c = b
  c.call(6)
end
# ---- &blk methods: escaping uses (must still work)
$kept = []
def keep(&b) = ($kept << b; b)
def ret(&b) = b
def as_arg(&b) = [b].size
def captured(&b) = [1].map { |x| b.call(x) }
def arity_of(&b) = b.arity
def stash(&b) = (@stash = b; :ok)

10.times do |i|
  out call_it(i) { |x| x * 2 }, nil_test, nil_test { |x| x + 1 }, truthy { |x| x * 3 }, truthy
  out fwd { |x| x + i }, fwd2 { |x| x - i }, yields_too { |x| x * 10 }, moved { |x| x + 100 }
  k = keep { |x| x + i }
  r = ret { i }
  out k.call(1), r.call, as_arg { }, captured { |x| x + i }, arity_of { |a, b| }, stash { i }
end
out $kept.map { |p| p.call(10) }, @stash.call

# ---- break / next / return through &blk methods and whitelisted builtins
def brk = call_it(1) { |x| break x + 41 }
def ret_from = (call_it(1) { |x| return x + 99 }; :not_here)
out brk, ret_from, call_it(2) { |x| next x * 7 }
def find_it(h) = h.each { |k, v| return k if v > 1 }
out find_it({ a: 1, b: 2 })

# ---- builtins newly whitelisted
h = { a: 1, b: 2, c: 3 }
out h.fetch(:z) { |k| k.to_s * 2 }, h.fetch(:a) { :never }
out h.any? { |k, v| v > 2 }, h.count { |k, v| v.odd? }, h.select { |k, v| v > 1 }, h.reject { |k, v| v > 1 }
out h.map { |k, v| [k, v * 2] }, h.filter_map { |k, v| k if v > 1 }, h.transform_values { |v| v * 10 }, h.transform_keys { |k| k.to_s }, h.sum { |k, v| v }
h2 = h.dup; h2.delete_if { |k, v| v == 2 }; out h2
h3 = h.dup; h3.keep_if { |k, v| v == 2 }; out h3
a = [5, 3, 1, 4]
out a.any? { |x| x > 4 }, a.all? { |x| x > 0 }, a.none? { |x| x > 9 }, a.find { |x| x < 4 }, a.detect { |x| x > 9 }
out a.find_index { |x| x == 1 }, a.index { |x| x == 4 }, a.count { |x| x.odd? }, a.sum { |x| x * 2 }, a.inject { |s, x| s + x }
out a.each_with_object([]) { |x, m| m << x * 2 }, a.flat_map { |x| [x, x] }, a.sort_by { |x| -x }, a.min_by { |x| x }, a.max_by { |x| x }
out a.group_by(&:odd?), a.partition { |x| x > 2 }, a.uniq { |x| x % 2 }, a.sort { |x, y| y <=> x }, a.filter_map { |x| x * 2 if x > 2 }
out a.each_slice(2).to_a, a.each_cons(2).to_a, (b = a.dup; b.sort_by! { |x| x }; b), (b = a.dup; b.select! { |x| x > 2 }; b)
out a.each_slice(2) { |x| x }, (c = []; a.each_cons(3) { |x| c << x }; c)
out (1..6).each_slice(2).map { |x| x.sum }, (1..4).any? { |x| x > 3 }, (1..4).inject { |s, x| s * x }, (1..4).each_with_object([]) { |x, m| m << x }
out "a-b-c".gsub("-") { |m| "+" }, "abc".sub(/b/) { |m| m.upcase }, (s = []; "a1b2".scan(/\d/) { |m| s << m }; s)
out (l = []; "x\ny\n".each_line { |x| l << x }; l), (l = []; "ab".each_char { |x| l << x }; l), (l = []; "ab".each_byte { |x| l << x }; l)
out catch(:t) { |t| 10.times { |i| throw t, i if i == 3 }; :no }, (n = 0; loop { n += 1; break n * 2 if n > 4 })
m = Mutex.new
out m.synchronize { :in_mutex }, Monitor.new.synchronize { :in_monitor }
class Mon; include MonitorMixin; def initialize = super(); def go = synchronize { :mixin }; end
out Mon.new.go
# break out of whitelisted builtins
out [1, 2, 3].each { |x| break x * 5 if x == 2 }, h.fetch(:q) { break :brk }, m.synchronize { break :mbrk }, m.locked?

# ---- exceptions / throw unwinding through frames holding frame blocks
def boom(&b) = b.call(0)
3.times do |i|
  r = begin
    boom { |x| raise "e#{i}" }
  rescue => e
    e.message
  end
  out r, catch(:x) { call_it(1) { |v| throw :x, v + i } }, (begin; [1].each { raise IOError, "io" }; rescue IOError => e; e.class; end)
end
out (begin; m.synchronize { raise "in sync" }; rescue => e; [e.message, m.locked?]; end)

# ---- a block made inside a frame block escapes later (fiber, enumerator, thread)
def mk = call_it(1) { |x| proc { x + 1 } }
pr = mk
GC.start
out pr.call
e = [1, 2, 3].map { |x| Enumerator.new { |y| y << x; y << x * 2 } }
out e.map(&:to_a)
f = h.fetch(:zz) { Fiber.new { Fiber.yield 1; 2 } }
out f.resume, f.resume
t = call_it(3) { |x| Thread.new { x * 3 } }
out t.value
out [1, 2].map { |x| [3].each_with_object([]) { |y, m| m << (proc { x + y }) } }.flatten.map(&:call)

# ---- Proc#call redefined: &blk methods must not hand the frame block over
class Proc
  alias_method :orig_call, :call
  def call(*a, &b)
    $seen = self
    orig_call(*a, &b)
  end
end
out call_it(7) { |x| x + 1 }
GC.start
out $seen.call(1)
class Proc
  alias_method :call, :orig_call
end

# ---- GC churn while frame blocks are live
50.times do |i|
  r = call_it(i) { |x| Array.new(50) { |j| "s#{x}#{j}" }.size }
  r2 = h.fetch(:none) { |k| (1..30).map { |q| q.to_s * 3 }.size }
  raise "bad" unless r == 50 && r2 == 30
end
out :done
