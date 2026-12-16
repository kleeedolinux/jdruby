# yj8: Array front removal / insertion (deque buffer) semantics == CRuby.
def chk(tag, a) = puts("#{tag}: #{a.size} #{a.first(3).inspect} #{a.last(3).inspect} #{a.sum { |x| x.is_a?(Integer) ? x : 0 }}")
q = []
100_000.times { |i| q << i; q.shift if i.odd? }
chk(:queue, q)
q = (1..50).to_a
r = []
r << q.shift(3) << q.shift << q.shift(0) << q.slice!(0, 4) << q.slice!(0)
p r, q.size
GC.start
chk(:after_gc, q)
u = []
1000.times { |i| u.unshift(i) }
chk(:unshift, u)
u.unshift(:a, :b, :c)
chk(:unshift3, u)
u.prepend("s")
p u.first(5)
m = (1..20).to_a
10.times { m.shift; m.push(m.size); m.unshift(-1) if m.size.even? }
p m
s = Array.new(30) { |i| "x#{i}" }
5.times { s.shift }
d = s.dup
s.shift
p d.size, s.size, d.first, s.first, d.frozen?
s.sort!
s.map! { |x| x + "!" }
p s.first(2), s.size
f = (1..10).to_a
f.shift
f.freeze
begin; f.shift; rescue => e; p e.class; end
p Marshal.load(Marshal.dump(f)), f.hash == (2..10).to_a.hash, f == (2..10).to_a
e = (1..10).to_a
seen = []
e.each { |x| seen << x; e.shift if x == 3 }
p seen, e
z = (1..100).to_a
60.times { z.shift }
z.concat((1..100).to_a)
z.insert(1, :ins)
z.delete_at(0)
p z.size, z.first(3), z.flatten.size, z.compact.size, z.reverse.first, z.rotate(2).first
w = []
200_000.times { |i| w.push(i); w.push(i); w.shift }
p w.size, w.first, w.last
big = Array.new(5000) { |i| [i] }
4000.times { big.shift }
GC.start
p big.size, big.first, big.last, big.flatten.sum
k = %w[a b c d e]
k.shift
k.unshift("z")
k.clear
k << 1
k.unshift(0)
p k
t = Time.now
n = 0
qq = [1]
2_000_000.times { qq.push(n += 1); qq.shift }
p qq, (Time.now - t) < 30
p :ok
