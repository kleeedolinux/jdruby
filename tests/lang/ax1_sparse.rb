# ax1: sparse Arrays (a store far past the end, Array.new(n)) behave like dense ones.
def try
  yield
rescue => e
  e.class
end

def show(tag, a)
  puts "#{tag}: size=#{a.size} empty=#{a.empty?} first=#{a.first.inspect} last=#{a.last.inspect}"
end

a = []
a[5000] = :x
show "hole", a
p a[0], a[4999], a[5000], a[5001], a[-1], a[-2], a[-5001], a[-5002]
p a.count(nil), a.compact, a.count, a.count(:x)
a << "tail"
a.push(1, 2)
show "pushed", a
p a[5001], a[5002], a[5003], a.length
a[10] = "ten"
a[20] = nil
a[4000] = 4.5
p a[10], a[20], a[4000], a.compact
n = 0
a.each { |x| n += 1 if x }
p n
s = 0
a.each_with_index { |x, i| s += i if x }
p s
c = 0
a.each_index { |i| c += 1 }
p c
p a.fetch(10), (a.fetch(9_999_999) rescue "IndexError")
begin
  a[-6000] = 1
rescue IndexError => e
  puts e.message
end
p a.pop, a.size
p a.index("ten"), a.include?(4.5), a.rindex(:x)
p a.select { |x| x }.size, a.reject(&:nil?)
b = a.dup
b[1] = :b
p a[1], b[1], a == b, a.size == b.size
p a.first(3), a.last(3), a[5000, 3], a[9..11], a.take(2), a.values_at(10, 5000, 99)
a.clear
show "cleared", a

# big hole, many scattered stores (the table grows), strings survive collections
g = []
g[400_000] = "end"
1500.times { |i| g[(i * 1999) % 400_000] = "v#{i}" }
GC.start
p g.size, g[0], g[1999], g[1999 * 1499 % 400_000], g[400_000], g[399_999]
p g.compact.size, g.count(nil)
k = 0
g.each_with_index { |x, i| k += i if x }
p k
g[400_000] = nil
p g.last, g.size, g.compact.size
g.freeze
p g.frozen?, g[1999], try { g[5] = 1 }, try { g << 1 }, try { g[9_000_000] = 1 }, g.size

# becomes dense when a quarter is set
d = []
d[2000] = 0
2000.times { |i| d[i] = i }
p d.size, d.sum, d[1999], d[2000], d.take(4)
d.concat([7, 8])
p d.size, d.last

# Array.new(n): all nil, then used every way
z = Array.new(70_000)
show "new", z
p z[0], z[69_999], z[70_000], z.count(nil), z.compact
z[69_999] = 1
z[5] = 2
p z.size, z[5], z[69_999], z.compact, z.count(nil)
z.fill(0)
p z.size, z.sum, z[100]
y = Array.new(100_000)
100_000.times { |i| y[i] = i }
p y.size, y[99_999], y.sum
w = Array.new(80_000)
w.map! { 1 }
p w.sum
u = Array.new(66_000)
u.unshift(:h)
p u.size, u[0], u[1]
v = Array.new(66_000)
p v.inspect.size, v.hash == Array.new(66_000).hash, v == Array.new(66_000), v.uniq, v.any?, v.none?
t = Array.new(70_000)
t.delete_at(0)
p t.size
t[100_000] = :far
p t.size, t.last, t.reverse.first, t.shift, t.size
q = Array.new(70_000, nil)
q.push(:a)
p q.size, q.last, q.first, q.max_by { |x| x ? 1 : 0 }
r = Array.new(65_536)
r2 = r + [1]
p r2.size, r2.last, (r * 2).size, r.first(2), r.sample, r.min

# subclass and not-an-Array-literal cases stay correct
class MyA < Array; end
m = MyA.new
m[4000] = 1
p m.class, m.size, m[4000], m.compact

# sort / slices / multiple assignment over a hole
h = []
h[3000] = 3
h[1500] = 1
p h.compact.sort, h.each_slice(1000).map { |x| x.compact }, h.find_index(1), h.to_a.size
x1, x2 = h[1500], h[3000]
p x1 + x2
h[1500..1502] = [:a, :b]
p h.size, h[1500], h[1501], h[2999]
h.insert(10, :ins)
p h.size, h[10]
p h.reverse_each.first, h.each_cons(2).first, h.zip(h).size, h.flatten.size, h.rotate.size
