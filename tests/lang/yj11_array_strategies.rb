# yj11: packed fixnum / flonum Array strategies: every transition must be
# invisible (output identical to CRuby).
def show(tag, a) = puts "#{tag}: #{a.inspect} #{a.size} #{a.hash == a.dup.hash}"

a = [1, 2, 3, 4, 5]
show :lit, a
a << 6; show :push_fix, a
a << "s"; show :push_str, a
GC.start
show :after_gc, a

b = [1, 2, 3]
b << 1.5; show :mix_float, b
b[0] = nil; show :nil_store, b
c = [1.5, 2.5, -0.0, Float::NAN]
show :flo, c
p c[2].equal?(-0.0), c[3].nan?, c.sum.nan?
c << 3; show :flo_int, c
d = [1, 2, 3]
d[1] = 2**70; show :bignum, d
d[5] = 7; show :grow, d
e = (1..20).to_a
show :range, e
e.map! { |x| x.to_s }; show :map_bang, e
GC.start; show :map_gc, e
f = [3, 1, 2].sort; show :sort, f
f.sort!.reverse!; show :sortb, f
g = Array.new(5, 0); g[2] = :sym; show :anew, g
h = [1, 2, 3].map { |x| x * 1.5 }; show :mapflo, h
h.push(Object.new.to_s.size); show :hpush, h
s = (1..40).to_a
t = s[5, 20]; t[0] = "x"; show :slice_w, t; show :slice_src, s
s[6] = [1]; show :src_w, s; show :slice2, t
fz = [1, 2].freeze
begin; fz << 3; rescue => ex; puts ex.class; end
m = Marshal.load(Marshal.dump([1, 2, 3, 4.5]))
show :marshal, m
k = [5, 6, 7]
k.each_with_index { |x, i| k[i] = x.to_s if i == 0; print x, " " }
puts; show :iter_mut, k
z = [1, 2, 3]
z.unshift("a"); show :unshift, z
w = [1, 2, 3, 4]
w.concat(["x"]); show :concat, w
w.compact!; w.uniq!; w.rotate!; show :misc, w
r = (1..10).to_a.shuffle(random: Random.new(42)); show :shuffle, r
q = [1, 2, 3]
q.fill { |i| "v#{i}" }; GC.start; show :fill, q
o = [10, 20, 30]
o.replace([Object, Kernel]); GC.start; show :replace, o
1000.times do |i|
  x = [i, i + 1, i + 2]
  x << "s#{i}"
  x[1] = [i]
  raise "bad #{i}" unless x[3] == "s#{i}" && x[1] == [i]
end
GC.start
p [1, 2, 3].sum, [2**61, 2**61, 2**61].sum, [0.1, 0.2, 0.3].sum, [0.1] * 10 == [0.1] * 10, ([0.1] * 10).sum
p [1.5].tap(&:pop).sum, [3].tap(&:pop).sum, [1, 2].sum(0.5), [1.0, -0.0].sum, [-0.0, -0.0].sum
p (1..100).to_a.sum, (1..100).map { |x| x / 3.0 }.sum, [1, 2, 3].sum { |x| x * 2 }
def jst(a, i, x) = (a[i] = x)
def jpu(a, x) = (a << x)
300.times do |k|
  a = [1, 2, 3, 4]
  jst(a, 1, k)
  jst(a, 2, (k.odd? ? nil : "s#{k}"))
  jpu(a, 5)
  jpu(a, 1.5) if k % 3 == 0
  f = [1.5, 2.5]
  jst(f, 0, 3)
  jpu(f, "x#{k}") if k.even?
  GC.start if k % 50 == 0
  s = a.sum(0) { |e| e.is_a?(Integer) ? e : 0 }
  raise "jit #{k} #{a.inspect} #{s}" unless a.size == (k % 3 == 0 ? 6 : 5) && f[0] == 3
  raise "jit f #{k}" if k.even? && f[2] != "x#{k}"
  raise "sum #{k}" unless [k, 1].sum == k + 1 && [1.5, 2.5].tap { |z| jst(z, 0, 1) }.sum == 3.5
end
puts :done
