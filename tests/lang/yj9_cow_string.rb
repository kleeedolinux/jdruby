# yj9: copy-on-write substrings (shared buffers): every mutation path on
# both sides must leave the other side unchanged.
big = ("abcdefghij" * 200).dup # 2000 bytes, buffer-backed
s1 = big.byteslice(100, 1000)
s2 = big[100, 1000]
s3 = big.byteslice(1000..)
p [s1.size, s2.size, s3.size, s1 == s2]
# mutate the source in every way
big[100] = "X"
p [s1[0], s2[0], big[100]]
big << "tail"
big.replace("q" * 900)
p [s1[0, 5], s3[0, 5], s3.size]
# mutate a slice: source and sibling unchanged
src = ("0123456789" * 300).dup
a = src.byteslice(10, 2000)
b = src.byteslice(10, 2000)
a << "!"
a.setbyte(0, 65)
p [a[0], b[0], src[10], a.size, b.size]
b.upcase!
p [b[0, 3], src[10, 3]]
c = src[5, 1500]
c.sub!(/5/, "Z")
p [c[0], src[5]]
d = src[0, 1200]
d.force_encoding("BINARY")
d.clear
p [d.size, src.size]
e = src[0, 1200]
e.slice!(0, 600)
p [e.size, e[0], src[0]]
f = src[0, 1200]
f.insert(0, "-")
p [f[0, 2], src[0, 2]]
g = src[0, 1200]
g.chop!; g.chomp!("8"); g.squeeze!; g.reverse!
p [g[0, 3], src[0, 3]]
h = src[0, 1200]
h.prepend("P")
p [h[0, 2], src[0, 1]]
# shifting a tail repeatedly (puma write retry shape)
buf = ("x" * 100_000 + "y").dup
t = Time.now
while buf.bytesize > 1
  buf = buf.byteslice(16, buf.bytesize - 16) || ""
end
p buf
# frozen, Marshal, dup, +@
fz = src.byteslice(0, 1000).freeze
p [fz.frozen?, Marshal.load(Marshal.dump(fz)) == fz]
m = +fz
m << "z"
p [m.size, fz.size]
du = src[0, 1000].dup
du[0] = "D"
p [du[0], src[0]]
# non-ASCII
u = ("héllo wörld " * 100).dup
us = u[1, 600]
u[1] = "E"
p [us[0], u[1], us.encoding, us.size]
# encoding of the result follows the source
bin = ("\xff" * 1000).b
bs = bin.byteslice(1, 800)
p [bs.encoding, bs.bytesize, bs.valid_encoding?]
# GC pressure with live slices
keep = []
200.times { |i| s = ("k#{i}" * 300); keep << s.byteslice(3, 700); keep << s[2, 650] }
GC.start
p keep.map(&:size).sum, keep[17][0, 4], keep[-1][0, 3]
# a shared String replaced by shorter content (grows to less than its length)
procs = []
50.times do |i|
  src = ("r#{i}" * 2000).dup
  sl = src.byteslice(0, 3000)
  src.replace("short#{i}")
  sl.replace("tiny")
  procs << proc { i } << [src, sl]
end
GC.start
p procs.select { |x| x.is_a?(Proc) }.map(&:call).sum, procs[1], procs[-1]
