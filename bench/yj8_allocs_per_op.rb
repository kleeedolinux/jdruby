# yj8: allocations per operation (GC.stat(:total_allocated_objects) deltas), CRuby vs JDRuby.
#   ruby bench/yj8_alloc_micro.rb
def cnt(label, n = 2000)
  yield # warm
  yield
  GC.start
  a = GC.stat(:total_allocated_objects)
  n.times { yield }
  d = GC.stat(:total_allocated_objects) - a
  printf("%-34s %8.2f\n", label, d.to_f / n)
end

GEMRE = %r{\A(/home/ubuntu/jdruby/gems-test/home|/usr/lib/ruby/gems/4.0.0)/(bundler/)?gems/([^/]+)-([\w.]+)/(.*)}
FGP = /\A[^\/]+ \([\w.]+\) /
line = "/home/ubuntu/jdruby/gems-test/home/gems/activesupport-8.1.4.1/lib/active_support/notifications.rb:12:in 'foo'"
noline = "/home/ubuntu/app/app/controllers/posts_controller.rb:12:in 'index'"
s = "abc/def"
h = { a: 1, b: 2 }
cnt("sub match (gem line)") { line.sub(GEMRE, '\3 (\4) \5') }
cnt("sub nomatch") { noline.sub(GEMRE, '\3 (\4) \5') }
cnt("match? hit") { FGP.match?(line) }
cnt("match? miss") { FGP.match?(noline) }
cnt("=~ in cond") { 1 if noline =~ /posts/ }
cnt("start_with? str") { noline.start_with?("/usr/lib") }
cnt("include?") { noline.include?("<internal:") }
cnt("gsub nomatch") { s.gsub("%", "%25") }
cnt("gsub regexp nomatch") { s.gsub(/[%]/, "%25") }
def deep(n, &b) = n == 0 ? b.call : deep(n - 1, &b)
cnt("each_caller_location x10 (break)", 500) { deep(20) { i = 0; Thread.each_caller_location { |l| i += 1; break if i == 10 } } }
cnt("each_caller_location x10 +to_s", 500) { deep(20) { i = 0; Thread.each_caller_location { |l| l.to_s; i += 1; break if i == 10 } } }
cnt("caller_locations(1,1)", 500) { deep(20) { caller_locations(1, 1) } }
cnt("caller(1,1)", 500) { deep(20) { caller(1, 1) } }
cnt("hash dup") { h.dup }
cnt("hash merge") { h.merge(c: 3) }
cnt("hash literal 2") { { a: 1, b: 2 } }
cnt("hash literal 9") { { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8, i: 9 } }
cnt("array literal 3") { [1, 2, 3] }
cnt("array literal 10") { [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] }
cnt("str literal") { "abc" }
cnt("str 100B") { "x" * 100 }
cnt("str 600B") { "x" * 600 }
cnt("interp") { "a#{s}b" }
cnt("str dup 600B") { (@b ||= "x" * 600).dup }
cnt("str [] slice 300B") { (@b ||= "x" * 600)[100, 300] }
def kw(a:, b: 2) = a
def kwr(**kw) = kw
def spl(*a) = a
cnt("kwargs call") { kw(a: 1, b: 3) }
cnt("**kw call") { kwr(a: 1) }
cnt("*args call") { spl(1, 2) }
cnt("send sym") { send(:kw, a: 1) }
cnt("sym to_s") { :abc.to_s }
cnt("float add") { 1.5 + 2.25 }
cnt("each_with_index") { [1, 2].each_with_index { |x, i| } }
cnt("map w/o block") { [1, 2].map.with_index { |x, i| } }
cnt("multiple assign") { a, b = 1, 2 }
cnt("proc literal") { proc { } }
cnt("lambda literal") { -> { } }
class Tgt; def m(a, b = 1, k: 2) = a; def n(*) = 1; def o(a) = a; end
class Fw
  def initialize = @t = Tgt.new
  def m(...) = @t.m(...)
  def n(...) = @t.n(...)
  def disp(meth, *args, **kw, &b) = @t.send(meth, *args, **kw, &b)
  def m2(...) = disp(:m, ...)
  def o(...) = @t.o(...)
end
FW = Fw.new
cnt("(...) fwd 1 arg") { FW.m(1) }
cnt("(...) fwd 1 arg + kw") { FW.m(1, k: 3) }
cnt("(...) fwd 1 arg req-only callee") { FW.o(1) }
cnt("(...) fwd 0 args to (*)") { FW.n }
cnt("*args,**kw send fwd") { FW.disp(:m, 1) }
cnt("(...) -> *args,**kw send") { FW.m2(1) }
cnt("(...) -> *args,**kw send + blk") { FW.m2(1) { } }
cnt("gsub block 2 hits") { "a b c".gsub(/ /) { |x| "%20" } }
cnt("gsub block 0 hits") { "abc".gsub(/ /) { |x| "%20" } }
