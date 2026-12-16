# al1: objects allocated per op, to compare with CRuby (GC.stat total_allocated_objects)
def cnt(label)
  yield
  GC.disable
  a = GC.stat(:total_allocated_objects)
  1000.times { yield }
  b = GC.stat(:total_allocated_objects)
  GC.enable
  printf("%-28s %6.2f\n", label, (b - a) / 1000.0)
end
class K
  def kw(a, k: 1, j: 2) = a
  def kwr(a, k: 1, **o) = a
  def rest(*a) = a
  def opts(a, **o) = o
  def fwd(...) = kw(...)
  def fwd2(...) = rest(...)
  def mm_target(x) = x
  def method_missing(n, *a, **k, &b) = n == :ghost ? a.size : super
  def respond_to_missing?(n, p = false) = n == :ghost || super
  def blk = yield(1, k: 2)
  def dm_base(x) = x
  define_method(:dm) { |x, k: 1| x }
end
class Sub < K
  def kw(a, k: 1, j: 2) = super
  def rest(*a) = super
end
o = K.new
s = Sub.new
h = { k: 1 }
e = {}
big = { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 }
arr = [1, 2, 3]
x = "abc"
y = 12
sym = :hello
cnt("kw literal") { o.kw(1, k: 2) }
cnt("kw literal 2") { o.kw(1, k: 2, j: 3) }
cnt("kw none") { o.kw(1) }
cnt("kw **h") { o.kw(1, **h) }
cnt("kw **e") { o.kw(1, **e) }
cnt("kwrest literal") { o.kwr(1, k: 2, z: 3) }
cnt("opts **e") { o.opts(1, **e) }
cnt("splat rest") { o.rest(*arr) }
cnt("splat+kw **e") { o.rest(*arr, **e) }
cnt("fwd kw") { o.fwd(1, k: 2) }
cnt("fwd rest") { o.fwd2(1, 2) }
cnt("super kw") { s.kw(1, k: 2) }
cnt("super rest") { s.rest(1, 2) }
cnt("send kw") { o.send(:kw, 1, k: 2) }
cnt("public_send") { o.public_send(:kw, 1) }
cnt("method_missing") { o.ghost(1, 2) }
cnt("respond_to? mm") { o.respond_to?(:ghost) }
cnt("yield kw") { o.blk { |a, k: 0| a } }
cnt("define_method kw") { o.dm(1, k: 2) }
pr = proc { |a, k: 1| a }
cnt("proc.call kw") { pr.call(1, k: 2) }
cnt("interp 2") { "#{x}-#{y}" }
cnt("interp 3 sym") { "#{x}#{sym}#{y}" }
cnt("Symbol#to_s") { sym.to_s }
cnt("Integer#to_s") { y.to_s }
cnt("String#+") { x + x }
cnt("String#*") { x * 3 }
cnt("merge e") { h.merge(e) }
cnt("merge h") { big.merge(h) }
cnt("dup small") { h.dup }
cnt("dup big") { big.dup }
cnt("to_h") { big.to_h }
cnt("slice") { big.slice(:a, :b) }
cnt("except") { big.except(:a) }
cnt("transform_values") { big.transform_values { |v| v } }
cnt("each_with_object") { arr.each_with_object([]) { |v, a| a << v } }
cnt("map") { arr.map { |v| v } }
cnt("block_given? &b") { o.blk(&pr) rescue nil }
cnt("caller_locations(1,1)") { caller_locations(1, 1) }
cnt("caller(1,1)") { caller(1, 1) }
cnt("frozen lit -@") { -"abc" }
cnt("sub str") { x.sub("b", "c") }
cnt("gsub re") { x.gsub(/b/, "c") }
cnt("start_with?") { x.start_with?("a") }
cnt("delete_prefix miss") { x.delete_prefix("z") }
