# cpx5: dispatch from Rust with a filled cache calls builtins through their
# trampolines (JDRUBY_DISPATCH_DIRECT); redefinition, visibility, method_missing
class HW < Hash; end
class AW < Array; end
class SW < String; end
h = HW.new; h[:a] = 1
a = AW.new([1, 2, 3])
s = SW.new("ab")
r = []
3000.times do |i|
  r << h[:a] << a[1] << (s == "ab") << (a == [1, 2, 3]) << s.send(:length) << a.public_send(:first)
  r << [1, :x, "y"].map(&:to_s).join << 5.send(:+, i) << h.respond_to?(:fetch) << (s <=> "ac")
  r << [3, 1, 2].sort_by { |x| -x }.first << { b: 2 }.map { |k, v| [k, v] }.flatten.size
end
p r.size, r.first(12)
class HW; def [](k) = :over; end
class SW; def ==(o) = :eq; end
p h[:a], s == "zz", a.send(:size)
class AW; private def size = :priv; end
p((begin; a.send(:size); rescue => e; e.class; end), (begin; a.public_send(:size); rescue NoMethodError => e; e.class; end))
class AW; undef_method :size; end
p((begin; a.public_send(:size); rescue NoMethodError => e; e.class; end))
o = Object.new
def o.method_missing(n, *a) = [n, a]
def o.respond_to_missing?(n, p = false) = true
p o.send(:zz, 1), o.respond_to?(:qq)
module Pre; def length = 99; end
SW.prepend(Pre)
p s.send(:length), s.length
mods = [1, 2.0, :s, "s", nil, [1], { a: 1 }, 1..2]
p 2000.times.map { |i| mods[i % 8].send(:frozen?) }.tally
p 2000.times.map { |i| mods[i % 8].public_send(:class) }.uniq
def kw(a, b: 2) = [a, b]
p send(:kw, 1, b: 3), public_send(:respond_to?, :kw, true)
th = 4.times.map { |j| Thread.new { x = 0; 500.times { x += [j].send(:first) }; x } }
p th.map(&:value)
f = Fiber.new { 3.times { Fiber.yield [5].send(:last) } ; :end }
p 4.times.map { f.resume }
