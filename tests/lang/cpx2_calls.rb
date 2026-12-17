# cpx2: call paths compiled code takes on its own: inline argument binding
# (optional / &blk params), direct yield, per-site super cache, sends with &blk,
# plus the glob literal-run and plain-file write paths. Loops run each shape
# often enough for every tier.
require "tmpdir"

class A
  def opt(a, b = a + 1, c = b * 2) = [a, b, c]
  def optb(a, b = :d, &blk) = [a, b, blk ? blk.call(a) : nil]
  def only_blk(&blk) = blk
  def y1 = yield(1)
  def y2 = yield(1, 2)
  def y0 = yield
  def ynest = [1, 2].map { |x| yield x }
  def ybrk = [yield(1), :after]
  def each3 = (yield 1; yield 2; yield 3; :done)
  def sup(x) = [:a, x]
  def supb(x) = [:a, x, block_given? ? yield(x) : :noblk]
  def supo(x, y = 7) = [:a, x, y]
  def pass(&b) = y1(&b)
  def passn = y1(&nil)
  def give(b) = each3(&b)
end
class B < A
  def sup(x) = [:b, super]
  def supb(x) = [:b, super]
  def supo(x, y = 9) = [:b, super, super(x), super(x, y + 1)]
end
class C < B
  def sup(x) = [:c, super(x + 1)]
  def supb(x) = [:c, super { |v| v * 10 }]
end
module M
  def sup(x) = [:m, super]
end
class D < B
  include M
  def sup(x) = [:d, [1].map { |q| super(x + q) }]
end

def err
  yield
rescue => e
  "#{e.class}: #{e.message}"
end

a = A.new
objs = [A.new, B.new, C.new, D.new]
out = nil
400.times do |i|
  out = []
  out << a.opt(1) << a.opt(1, 5) << a.opt(1, 5, 6)
  out << a.optb(2) << a.optb(2, 3) << a.optb(2) { |v| v + i } << a.optb(2, 3) { |v| v * 2 }
  out << a.only_blk.inspect << a.only_blk { 1 }.call
  out << a.y1 { |x| x + 1 } << a.y1 { |x, y| [x, y] } << a.y2 { |x| x } << a.y2 { |x, y = 5, *z| [x, y, z] }
  out << a.y0 { |x = 4, y = 5| [x, y] } << a.y1 { |x = 4, y = 5| [x, y] } << a.y1 { |(x, y), z = 3| [x, y, z] }
  out << a.y1 { |x, &b| [x, b] } << a.ynest { |x| x * 3 } << a.ybrk { |x| break x + 40 }
  out << a.each3 { |x| next x } << [a.each3 { |x| break :stop if x == 2 }]
  out << (objs.map { |o| o.sup(i % 3) }) << (objs.map { |o| o.supb(2) }) << (objs.map { |o| o.supb(2) { |v| -v } })
  out << B.new.supo(1) << B.new.supo(1, 2)
  out << a.pass { |x| x + 5 } << a.pass(&:to_s) << a.pass(&2.method(:+)) << err { a.pass } << err { a.passn }
  s = 0
  out << a.give(proc { |x| s += x }) << s << a.give(lambda { |x| s -= x }) << s
  l = lambda { |x, y = 2| [x, y] }
  out << l.call(1) << l.(1, 3) << err { l.call } << err { l.call(1, 2, 3) }
  pr = proc { |x, y = 2| [x, y] }
  out << pr.call([8, 9]) << pr.call(8) << pr.call << pr.call(1, 2, 3)
  out << err { a.opt } << err { a.opt(1, 2, 3, 4) } << err { a.optb } << err { a.y1 }
  out << a.opt(*[1, 2]) << a.optb(*[1], &:succ)
end
out.each { |x| p x }

def ret_from_block(a) = (a.each3 { |x| return x * 100 if x == 2 }; :never)
p ret_from_block(a)

# glob: literal runs, missing components, braces, trailing parts
Dir.mktmpdir("cpx2") do |d|
  %w[a a/b a/b/c a/b/d a/x].each { |s| Dir.mkdir(File.join(d, s)) }
  %w[a/b/c/1.rb a/b/c/2.txt a/b/d/3.rb a/x/4.rb a/b/5.rb].each { |f| File.write(File.join(d, f), f) }
  g = ->(pat) { Dir.glob(File.join(d, pat)).map { |x| x.delete_prefix(d) }.sort }
  3.times do
    p g["a/b/c/*.rb"], g["a/b/c/1.rb"], g["a/b/nope/c/*.rb"], g["a/b/c/1.rb/x"], g["a/b/{c,d}/*.rb"]
    p g["a/b/c/"], g["a/b/c/../d/*"], g["a/./b/*"], g["a/b/**/*.rb"], g["{a/b,a/x}/**/*.{rb,txt}"], g["a/b/c/1.rb/"]
  end
  # plain-file writes: buffered, sync, append, after reopen
  f = File.open(File.join(d, "w.txt"), "w")
  f.sync = true
  50.times { |i| f.write("line #{i}\n") }
  f.print("x" * 10_000)
  f.close
  File.open(File.join(d, "w.txt"), "a") { |h| h << "tail\n" }
  s = File.read(File.join(d, "w.txt"))
  p s.size, s[0, 14], s[-6..]
  r, w = IO.pipe
  o = File.open(File.join(d, "o.txt"), "w")
  o.sync = true
  o.write("file\n")
  o.reopen(w)
  o.write("pipe\n")
  o.close
  w.close
  p r.read, File.read(File.join(d, "o.txt"))
end
