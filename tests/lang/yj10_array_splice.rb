# yj10: in-place splice (Array#[]=, insert, unshift, String#[]=, sub!) on
# inline, buffer, shared (COW) and deque-front storage.
a = (1..20).to_a
a[3, 2] = [:x, :y, :z, :w]
p a
a[0, 0] = [:h]
p a
a[5, 10] = []
p a
a[a.size, 0] = [1, 2, 3]
p a
b = (1..100).to_a
c = b[10, 50]          # shared slice
c[2, 3] = %w[q r]
p c.size, c[0, 6], b[10, 6]
q = (1..30).to_a
5.times { q.shift }
q[1, 1] = [:a, :b, :c]
q.insert(4, :i)
q.unshift(:u, :v)
p q
s = "hello world " * 10
t = s.dup
s[3, 4] = "XYZXYZXYZ"
s.sub!("world", "W")
s[0, 0] = ">>"
p s, t.size
x = []
1000.times { |i| x.insert(x.size / 2, i) }
p x.sum, x[0, 5], x[-5, 5]
y = Array.new(50) { |i| "s#{i}" }
GC.start
y[10, 20] = Array.new(30) { |i| "n#{i}" }
GC.start
p y.size, y[8, 4], y[-3, 3]
fz = [1, 2, 3].freeze
begin; fz[0, 1] = [9]; rescue => e; p e.class; end
