# obj1: bytes per object by kind. Line N allocates N objects of one kind
# (array pre-sized, so the line's allocations are only the measured kind).
# JDRuby: JDRUBY_TIER=0 JDRUBY_ALLOC_STATS=1 -> by-site table (bytes/count).
# CRuby: prints ObjectSpace.memsize_of averages.
N = 20000
require "objspace"
$a = Array.new(N)
class O0; end
class O2; def initialize; @a = 1; @b = 2; end; end
class O4; def initialize; @a = 1; @b = 2; @c = 3; @d = 4; end; end
class O8; def initialize; @a = 1; @b = 2; @c = 3; @d = 4; @e = 5; @f = 6; @g = 7; @h = 8; end; end
S = Struct.new(:a, :b, :c)
L23 = "x" * 23
L100 = "y" * 100
H8 = {a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8}
H9 = H8.merge(i: 9)
H1000 = (1..1000).to_h { |i| [i, i] }
A1000 = (1..1000).to_a
A16 = (1..16).to_a
def mk_env; x = 1; y = 2; -> { x + y }; end
R = {}
def m(name)
  GC.start
  i = 0
  t = 0
  while i < N
    $a[i] = yield(i)
    i += 1
  end
  if defined?(ObjectSpace.memsize_of) && RUBY_ENGINE == "ruby"
    require "objspace"
    $a.each { |o| t += ObjectSpace.memsize_of(o) }
    R[name] = t / N
  end
end
m("Object0") { O0.new }
m("Object2") { O2.new }
m("Object4") { O4.new }
m("Object8") { O8.new }
m("StrEmpty") { String.new }
m("StrShort5") { "ab" + "cde" }
m("Str23") { L23.dup << "" }
m("Str100") { L100 + "" }
m("Ary0") { [] }
m("Ary1") { [1] }
m("Ary3") { [1, 2, 3] }
m("Ary16") { A16.dup }
m("Ary1000") { A1000.dup }
m("Hash0") { {} }
m("Hash1") { {a: 1} }
m("Hash8") { H8.dup }
m("Hash9") { H9.dup }
m("Hash1000") { H1000.dup }
m("Float") { |i| 1.0e300 * (i + 1) }
m("Proc") { |i| proc { i } }
m("Lambda+Env") { mk_env }
m("Range") { |i| (i..i + 1) }
m("Struct3") { S.new(1, 2, 3) }
m("Method") { 1.method(:+) }
m("StrDynSym") { |i| "dyn#{i}".to_sym }
# yj7: ObjectSpace.memsize_of is implementation-specific (CRuby docs), so
# bench.py's output check (first impl = truth) compared object layouts and
# said WRONG for JDRuby; the sizes print only on request (OBJ1_PRINT=1).
if ENV["OBJ1_PRINT"] == "1"
  R.each { |k, v| puts "#{k} #{v}" }
else
  puts "kinds #{R.size}"
end
