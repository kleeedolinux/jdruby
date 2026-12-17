# cpx6: dup without the builtin initialize_copy call, interpolation of all-String
# parts built in place, match? without a region, UTF-8 / US-ASCII regexp fast paths.

# ---- dup: String (copy-on-write share must stay independent) ----
long = "abcdefghij" * 20
d = long.dup
d << "X"
p long.size, d.size, long.end_with?("j"), d.end_with?("X")
e = long.dup
long << "Y"
p e.size, long.size, e.end_with?("j")
f = long.dup
f.replace("zz")
p long.size, f
g = long.dup
long.clear
p g.size, long
s = "short"
t = s.dup
t.upcase!
p s, t, s.equal?(t), t.frozen?, "lit".freeze.dup.frozen?
p "é".force_encoding("BINARY").dup.encoding, "x".encode("UTF-16LE").dup.encoding
b = "x".dup; b.instance_variable_set(:@iv, 3); p b.dup.instance_variable_get(:@iv)

# ---- dup: user initialize_copy still runs ----
class S1 < String
  def initialize_copy(o)
    super
    $log = [:icopy, o.to_s]
    self << "!"
  end
end
x = S1.new("sub")
y = x.dup
p y, y.class, $log, x
class S2 < String; end
p S2.new("q").dup.class, S2.new("q").dup
class A1 < Array
  def initialize_copy(o); super; push(:copied); end
end
p A1.new([1, 2]).dup, A1.new([1]).dup.class
a = [1, [2, 3], "s"]
c = a.dup
c << 4
c[1] << :in
p a, c
big = (1..100).to_a
bd = big.dup
bd[0] = :x
big << :y
p big[0], bd[0], big.size, bd.size
class O1
  attr_accessor :v
  def initialize; @v = [1]; end
end
o = O1.new
od = o.dup
od.v << 2
p o.v, od.v.equal?(o.v)
class O2
  attr_reader :seen
  def initialize_copy(o); @seen = o.class; end
end
p O2.new.dup.seen
class O3
  def initialize_dup(o); @d = :dup_called; super; end
  def d; @d; end
end
p O3.new.dup.d
h = { a: 1 }
h.default = 5
hd = h.dup
hd[:b] = 2
p h, hd, hd[:zz], h.compare_by_identity.dup.compare_by_identity?
fz = "frozen".freeze
p fz.dup.frozen?, fz.clone.frozen?, fz.clone(freeze: false).frozen?
begin
  Object.new.send(:initialize_copy, 3)
rescue TypeError => ex
  p ex.message
end
# redefinition after dup has been used
class String
  alias_method :__ic, :initialize_copy
  def initialize_copy(o); $ic = true; __ic(o); end
end
$ic = false
"again".dup
p $ic
class String
  alias_method :initialize_copy, :__ic
  remove_method :__ic
end

# ---- interpolation ----
a1 = "a"; u = "ü"; bin = "\xFF".b; asc = "x".force_encoding("US-ASCII")
r = "#{a1}#{u}#{a1}"
p r, r.encoding, r.bytesize
r = "#{asc}#{asc}"
p r, r.encoding
r = "#{asc}#{u}"
p r.encoding
r = "#{u}#{asc}"
p r.encoding
r = "#{asc}#{bin}"
p r.encoding, r.bytes
begin
  "#{u}#{bin}"
rescue => ex
  p ex.class, ex.message
end
r = "#{""}#{asc}"
p r.encoding
r = "#{"".b}#{u}"
p r.encoding
e16 = "x".encode("UTF-16LE")
r = "#{e16}"
p r.encoding
begin
  "#{e16}#{u}"
rescue => ex
  p ex.class
end
n = 12; sym = :sy; nl = nil
p "#{n}-#{sym}-#{nl}-#{1.5}-#{[1]}", "v=#{a1}#{n}".encoding
class TS; def to_s; "ts!"; end; end
class TB; def to_s; 3; end; end
p "#{TS.new}|#{a1}", "#{TB.new}".start_with?("#<TB")
m = "m"
r1 = "#{m}"
r1 << "z"
p m, r1, r1.equal?(m), r1.frozen?
ssub = S2.new("sc")
p "#{ssub}".class, "#{ssub}#{ssub}".class
lng = "0123456789" * 30
r = "<#{lng}|#{lng}>"
p r.size, r[0], r[-1], r.count("|")

# ---- regexp ----
p "hello world".match?(/wor/), "hello".match?(/z/), "héllo".match?(/é/), "héllo".match?(/l+o\z/)
p "abc".match?(/(b)(c)/), $~.nil?
"zzz" =~ /z/
p "abc".match?(/(?<n>b)\k<n>?c/), $~[0]
p "ab".b.match?(/a/), "ab".b.match?(/\xE3/n), asc.match?(/x/), :sym.match?(/y/)
p "aé".match?(/\w\W/), "a\nb".match?(/a.b/), "a\nb".match?(/a.b/m), "AB".match?(/ab/i)
p "x".match?(/x/, 1), "xx".match?(/x/, 1), "é1".match?(/1/, 1), "é1".match?(/é/, 1)
begin
  "é".match?(Regexp.new("é".encode("EUC-JP")))
rescue => ex
  p ex.class
end
begin
  p(("é".encode("ISO-8859-1").match?(/\xE9/n)) ? 1 : 0)
rescue => ex
  p ex.class
end
p "é".encode("ISO-8859-1").b.match?(/\xE9/n), "abc".encode("ISO-8859-1").match?(/b/n)
[-> { "日本語".encode("EUC-JP").match?(/本/) }, -> { "日本語".encode("Shift_JIS") =~ /語/ },
 -> { "日本語".encode("EUC-JP").match?(Regexp.new("本".encode("EUC-JP"))) }, -> { "abc".encode("EUC-JP").match?(/b/) }].each do |f|
  p f.call
rescue => ex
  p ex.class
end
p "x".encode("UTF-16LE").match?(Regexp.new("x".encode("UTF-16LE")))
p "path/to/file.rb:12".sub(/\A(path|other)\/(.*)\z/) { "#{$1}:#{$2.size}" }, "abc".gsub(/b/, "é").encoding
p "ascii".force_encoding("US-ASCII").sub(/s/, "é").encoding, "ab".b.sub(/b/, "c").encoding
begin
  p((/\xE3/n =~ "é") ? 1 : 0)
rescue => ex
  p ex.class
end
begin
  /é/u =~ "\xFF".b
rescue => ex
  p ex.class
end
p "\xFF".force_encoding("UTF-8").valid_encoding?
begin
  "\xFF".force_encoding("UTF-8").match?(/x/)
rescue => ex
  p ex.class, ex.message
end

# ---- cpx7: dup/clone semantics around the fast paths ----
o = Object.new
def o.sing; :s; end
p o.clone.sing, o.dup.respond_to?(:sing)
module Ext; def ext; :e; end; end
o2 = Object.new.extend(Ext)
p o2.clone.ext, o2.dup.respond_to?(:ext)
fo = Object.new.freeze
p fo.dup.frozen?, fo.clone.frozen?, fo.clone(freeze: false).frozen?, Object.new.clone(freeze: true).frozen?
fs = "fs".dup.freeze
p fs.dup.frozen?, fs.clone.frozen?, fs.clone(freeze: false).frozen?
iv = Object.new; iv.instance_variable_set(:@a, [1]); iv.instance_variable_set(:@b, "b")
ivd = iv.dup
p ivd.instance_variables, ivd.instance_variable_get(:@a).equal?(iv.instance_variable_get(:@a))
sv = "sv".dup; sv.instance_variable_set(:@x, 1)
$ic2 = 0
class String
  alias_method :__ic2, :initialize_copy
  def initialize_copy(o); $ic2 += 1; __ic2(o); end
end
"bare".dup; sv.dup; S2.new("sub").dup; "cl".clone
sx = "sx".dup; def sx.hi; end; sx.dup
p $ic2, sv.dup.instance_variable_get(:@x)
class String
  alias_method :initialize_copy, :__ic2
  remove_method :__ic2
end
class P1; end
5.times { P1.new.dup }
module PreIC; def initialize_copy(o); super; @pre = :yes; end; end
P1.prepend(PreIC)
p P1.new.dup.instance_variable_get(:@pre)
class P2; end
5.times { P2.new.dup }
class P2; def initialize_dup(o); @idup = :late; super; end; end
p P2.new.dup.instance_variable_get(:@idup), P2.new.clone.instance_variable_get(:@idup)
class P3; def initialize_clone(o, freeze: nil); @icl = freeze; super; end; end
p P3.new.clone.instance_variable_get(:@icl), P3.new.clone(freeze: false).instance_variable_get(:@icl), P3.new.dup.instance_variable_get(:@icl)
class A2 < Array; def initialize(*a); super; @tag = :t; end; end
a2 = A2.new([1, 2]); a2d = a2.dup
p a2d.class, a2d, a2d.instance_variable_get(:@tag)
class H2 < Hash; end
h2 = H2.new; h2[:k] = 1; h2.instance_variable_set(:@h, 2)
p h2.dup.class, h2.dup, h2.dup.instance_variable_get(:@h)
St = Struct.new(:a)
st = St.new([1]); st.instance_variable_set(:@s, 3)
std = st.dup; std.a << 2
p std.a.equal?(st.a), std.instance_variable_get(:@s)
Dt = Data.define(:x)
dd = Dt.new(x: 1)
p dd.dup == dd, dd.dup.frozen?, dd.clone.frozen?
fin = Object.new
ObjectSpace.define_finalizer(fin, proc {})
oid = fin.object_id
fd = fin.dup
p fd.object_id == oid, fin.object_id == oid
ObjectSpace.undefine_finalizer(fin)
ar = [1, 2, 3].freeze
p ar.dup.frozen?, ar.clone.frozen?, ar.dup << 4

# ---- cpx7: interpolation edge cases ----
module IntRef; refine Integer do; def to_s(*); "REF"; end; end; end
module UseRef
  using IntRef
  def self.go(n); "#{n}"; end
end
p UseRef.go(3), "#{3}"
class NilClass; alias_method :__ts, :to_s; def to_s; "NIL!"; end; end
p "#{nil}|"
class NilClass; alias_method :to_s, :__ts; remove_method :__ts; end
class Symbol; alias_method :__ts, :to_s; def to_s; "SYM!"; end; end
p "#{:ab}|"
class Symbol; alias_method :to_s, :__ts; remove_method :__ts; end
p "#{:ab}|"
class TN; def to_s; nil; end; end
p "#{TN.new}".start_with?("#<TN")
chill = "chilled"
r = "#{chill}"
p r.frozen?, r.equal?(chill), "#{"a".freeze}".frozen?
bin2 = "\xC3".b
p "#{asc}#{bin2}".encoding, "#{bin2}#{asc}".encoding, "#{"é"}#{"x".b}".encoding
begin
  "#{"é".b}#{"é"}"
rescue => ex
  p ex.class
end
begin
  "#{u}#{"\xE9".force_encoding("ISO-8859-1")}"
rescue => ex
  p ex.class
end
p "#{"a".encode("UTF-16LE")}".encoding, "#{""}#{"a".encode("UTF-16LE")}".encoding

# ---- cpx7: match? edge cases ----
"zz" =~ /(z)/
p "abc".match?(/b/), $1, $~[0]
p "abc".match?(/c/, 2), "abc".match?(/c/, 3), "abc".match?(/a/, -3), "abc".match?(/a/, -1)
p :abc.match?(/b/), :abc.match?(/b/, 2), nil.to_s.match?(/x/)
p(/b/.match?("abc"), /b/.match?(nil), /b/.match?(:abc), /c/.match?("abc", 2))
begin
  "abc".match?(nil)
rescue => ex
  p ex.class
end
class MyRe < Regexp; end
mr = MyRe.new("b+")
p "abbb".match?(mr), mr.match?("x"), mr.class
fu = Regexp.new("é".force_encoding("UTF-8"), Regexp::FIXEDENCODING)
p "é".match?(fu), "abc".b.match?(fu), fu.fixed_encoding?
begin
  "é".encode("ISO-8859-1").match?(fu)
rescue => ex
  p ex.class
end
p "a\xFFb".b.match?(/b/), "a\xFF".b.match?(/\xFF/n)
begin
  "a\xFFb".force_encoding("UTF-8").match?(/b/)
rescue => ex
  p ex.class
end
p "ascii".force_encoding("US-ASCII").match?(/s/), "ascii".force_encoding("US-ASCII").match?(/é/)
