# obj1: Hash#replace / dup / clone reuse the destination's storage when it
# fits; every size class (inline <= 8, buffer, indexed) both ways, after
# deletes, compare_by_identity, defaults, self-replace.
def mk(n, off = 0) = (1..n).to_h { |i| [i + off, "v#{i + off}"] }
sizes = [0, 1, 8, 9, 40, 300]
sizes.each do |a|
  sizes.each do |b|
    h = mk(a)
    h.replace(mk(b, 1000))
    raise "bad #{a} #{b}" unless h == mk(b, 1000) && h.size == b
    (1000..1000 + b).each { |k| raise "miss #{a} #{b} #{k}" if b > 0 && k > 1000 && h[k] != "v#{k}" }
    h[-1] = :new
    raise "add #{a} #{b}" unless h[-1] == :new && h.size == b + 1
  end
end
puts "replace ok"
big = mk(300)
100.times { |i| big.delete(i * 3 + 1) }
d = big.dup
p [d.size, d == big, d[2], d[4], d.keys.first(5)]
d[5000] = 1
p [d.size, big.size, big.key?(5000)]
id = {}.compare_by_identity
k1 = "a"; k2 = "a"
id[k1] = 1; id[k2] = 2
c = id.dup
p [c.size, c.compare_by_identity?, c[k1], c[k2], c["a"]]
df = Hash.new(7); df[1] = 2
p [df.dup[99], Hash.new { |_, k| k * 2 }.dup[21]]
s = mk(20)
s.replace(s)
p s.size
w = mk(50)
w.replace(mk(3))
w[:x] = 1
p w
GC.start
x = mk(100).dup
100.times { |i| x["s#{i}"] = i }
p [x.size, x["s99"], x[100]]
