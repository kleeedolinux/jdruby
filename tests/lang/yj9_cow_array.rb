# yj9: copy-on-write Array slices: every mutation path on both sides must
# leave the other side unchanged (slices, first/last/take/drop, dup, to_a).
a = Array.new(100) { |i| i }
s = a[10, 50]
f = a.first(40)
l = a.last(30)
t = a.take(60)
d = a.drop(20)
du = a.dup
r = a[5..80]
p [s.size, f.size, l.size, t.size, d.size, du.size, r.size, s[0], l[0], d[0], r[-1]]
a[10] = :x
a << :y
a.shift
a.unshift(:z)
p [s[0], f[10], t[10], d[0], du[10], r[5], a[0], a[11], a.size]
s[0] = :s
f << :f
l.pop
t.unshift(:t)
d.shift
du.reverse!
r.map! { |x| x.is_a?(Integer) ? x * 2 : x }
p [s[0], a[11], f.size, f[-1], l.size, t[0], d[0], du[0], r[0], a[6]]
b = Array.new(64) { |i| "e#{i}" }
c = b[0, 40]
c.sort!.reverse!
c.concat([1, 2])
c.delete_at(3)
c.insert(2, :ins)
c.fill(:f, 10, 3)
c.compact!
c.uniq!
c.flatten!
c.rotate!
c.shuffle!(random: Random.new(1))
c.select! { |x| x != :f }
c.reject! { |x| x == 1 }
c.keep_if { true }
c.delete(:ins)
c.slice!(0, 2)
c.replace([9] * 30)
p [b[0], b[2], b[10], b.size, c.size, c.uniq]
# shared slices of shared slices, then GC
keep = []
200.times do |i|
  src = Array.new(50) { |k| "s#{i}-#{k}" }
  x = src[5, 40]
  y = x[3, 30]
  keep << y << x.drop(2)
  src.clear if i.even?
  x[0] = nil if i % 3 == 0
end
GC.start
p keep.size, keep[10][0], keep[11][0], keep[-1][-1], keep.map(&:size).sum
# frozen sources and results, Marshal, hash/eql/<=>, pack, flatten, sort
fz = Array.new(40) { |i| i }.freeze
sl = fz[0, 30]
p [sl.frozen?, (sl << 1).size, fz.size, Marshal.load(Marshal.dump(fz[1, 25])) == fz[1, 25]]
p [fz[0, 20].hash == fz.first(20).hash, fz[0, 20].eql?(fz.take(20)), fz[1, 20] <=> fz[0, 20], fz[0, 20].pack("C*").size]
n = [[1, 2], [3, [4]]] * 10
p [n[0, 18].flatten.size, n.drop(1).sort.first, n.dup.flatten!.size]
# iteration while mutating the shared source / slice
it = Array.new(30) { |i| i }
cp = it.dup
sum = 0
cp.each { |x| sum += x; it[0] = 99 if x == 5 }
p [sum, it[0], cp[0]]
m = it[0, 20]
m.each_with_index { |x, i| m[i + 1] = -1 if i == 2 && i + 1 < m.size }
p [m[3], it[3]]
# splat and to_a of subclass
class Sub < Array; end
sa = Sub.new(30) { |i| i }
ta = sa.to_a
ta << 1
p [ta.class, sa.size, ta.size, sa.entries.class]
def spl(*r) = r.size
p spl(*a[0, 50])
# compiled a[i] = v / a << v on shared Arrays (tier fast paths must copy first)
def setter(x, i, v)
  x[i] = v
  x
end
def pusher(x, v) = x << v
base = Array.new(40) { |i| i }
2000.times do |k|
  sh = base[0, 30]
  setter(sh, k % 30, :w)
  pusher(base.drop(10), :p)
end
p [base.count(:w), base.size, base[0, 30].count(:w)]
