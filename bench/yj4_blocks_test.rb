# yj4: stack-proc semantics; output must equal CRuby's.
def y1; yield 1; end
def y2(a); a.each { |x| yield x }; end
def cap(&b) = b
def bg; block_given?; end
def via_proc; [1].map { |x| yield(x) }; end
def bind_it; binding; end
def br; [1, 2, 3].each { |x| return x * 10 if x == 2 }; 0; end
def nested; y1 { |a| y1 { |b| yield a + b } }; end
def esc_inner; pr = nil; y1 { pr = proc { yield 5 } }; pr; end
class P; def m; yield 3; end; end
class C < P; def m; super; end; end
def fwd(&) = y1(&)
def mm_test; Object.new.tap { |o| def o.method_missing(n, *a) = yield(n); }; end

out = []
out << y1 { |x| x + 1 }
s = 0; y2([1, 2, 3]) { |x| s += x }; out << s
out << cap { 7 }.call
out << bg {} << bg
out << via_proc { |x| x * 2 }.inspect
out << br
out << [1, 2, 3].each { |x| break x * 100 if x == 2 }
out << nested { |c| c }
out << esc_inner { |v| v + 1 }.call
out << C.new.m { |v| v * 3 }
out << fwd { 42 }
r = 5.times.map { |i| i }; out << r.inspect
out << (1..4).each_with_object([]) { |i, a| a << i }.inspect
h = {a: 1}; h.each { |k, v| out << "#{k}#{v}" }
out << [3, 1, 2].sort_by { |x| -x }.inspect
t = Thread.new { y1 { |x| x + 9 } }; out << t.value
f = Fiber.new { y1 { |x| Fiber.yield x; x + 1 } }; out << f.resume << f.resume
e = [1, 2].each; out << e.next
def lj; [1].each { |x| return proc { next x } }; end
out << lj.call
def keep; @k = nil; y1 { @k = lambda { 1 } }; @k; end
out << keep.call
def catcher; catch(:t) { [1].each { throw :t, 9 } }; end
out << catcher
def deep(n, &b) = n == 0 ? b : deep(n - 1, &b)
out << deep(5) { 11 }.call
def loopy; i = 0; loop { i += 1; break if i > 3 }; i; end
out << loopy
def defm; c = Class.new; c.define_method(:z) { 77 }; c.new.z; end
out << defm
def ie; 5.instance_eval { self + 1 }; end
out << ie
x = 0; 1000.times { [1, 2].each { |a| x += a } }; out << x
def gc_churn; a = []; 2000.times { |i| [i].each { |v| a << v.to_s } }; GC.start; a.size; end
out << gc_churn
puts out.join(",")
