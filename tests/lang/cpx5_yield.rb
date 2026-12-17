# cpx5: baseline direct yield (JDRUBY_BL_YIELD) and leaf builtins: results equal CRuby
def y1; yield 1; end
def y2; yield 1, 2; end
def y0; yield; end
def ynext; yield 5; end
def ybrk; r = yield 3; [:after, r]; end
def yret; [1, 2].each { |x| return x * 10 if x == 2 }; :no; end
def ynest; y1 { |a| yield a + 1 }; end
def ynoblk; yield; end
def ysplat(a); yield(*a); end
def ykw; yield(k: 1); end
def ylam(&b); y2(&b); end

acc = []
4000.times do |i|
  acc << y1 { |x| x + i }
  acc << y2 { |a, b| a + b }
  acc << y2 { |a| a }
  acc << y0 { :z }
  acc << ynext { |v| next v * 2; :never }
  acc << ybrk { |v| break v + 100 }
  acc << yret
  acc << ynest { |q| q * 3 }
  acc << ysplat([1, 2]) { |a, b| [a, b] }
  acc << ykw { |k:| k }
  acc << y1(&:succ)
  acc << ylam(&->(a, b) { a * b })
  acc << (begin; ylam(&->(a) { a }); rescue ArgumentError => e; e.class; end)
  acc << (begin; ynoblk; rescue LocalJumpError => e; e.message; end)
  acc << y1 { |x| raise "boom" if i == 3999; x }
rescue => e
  acc << e.message
end
p acc.size, acc.first(16), acc.last(3)
o = Object.new
def o.each; yield 1; yield 2; end
p o.to_enum(:each).to_a
f = Fiber.new { y1 { |x| Fiber.yield x; x + 1 } }
p f.resume, f.resume
t = Thread.new { s = 0; 2000.times { s += y1 { |x| x } }; s }
p t.value

# leaf builtins with guards
h = { a: 1, "s" => 2, 3 => 4 }
k = "s".dup
r = []
3000.times do
  r << h.key?(:a) << h.key?("s") << h.key?(k) << h.key?(:zz) << h.fetch(:a) << h.fetch(3)
  r << (h.fetch(:nope) { |kk| kk }) << (begin; h.fetch(:nope); rescue KeyError => e; e.class; end)
  r << :sym.name << "x".freeze << [1, 2].first << [1, 2].last << [].first
end
hd = Hash.new { |hh, kk| kk.to_s }
p r.size, r.first(13), hd.key?(:q), hd.fetch(:q, 9)
class KH < Hash; def key?(k) = :sub; end
p KH.new.key?(1)
kd = Object.new
def kd.hash = 1
def kd.eql?(o) = true
p({ kd => 1 }.key?(Object.new.tap { |z| def z.hash = 1; def z.eql?(o) = true }))
fz = {a: 1}.freeze
p fz.key?(:a), fz.fetch(:a)
ci = {}.compare_by_identity; s1 = "a"; ci[s1] = 1
p ci.key?(s1), ci.key?("a".dup)
