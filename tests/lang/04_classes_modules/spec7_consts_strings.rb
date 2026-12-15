# spec7: constant lookup/visibility, const_source_location, String#[]=, pack P,
# gsub/scan $~, caller_locations ranges, Integer("0d..", 10), Hash identity.
module SCMod
  INC = :inc
end
class Object
  include SCMod
end
module SCOuter
  class Parent; PCONST = 1; end
  class Child < Parent; end
  SECRET = 42
  private_constant :SECRET
  def self.peek = SECRET
end
p SCOuter::Child::PCONST
p SCOuter::Child::INC
begin
  SCOuter::SECRET
rescue NameError => e
  p e.message, e.name
end
p defined?(SCOuter::SECRET), SCOuter.peek
SCOuter.send(:public_constant, :SECRET)
p SCOuter::SECRET
begin
  SCOuter.send(:private_constant, :NOPE)
rescue NameError => e
  p e.message
end
X_LOC = 1
p Object.const_source_location(:X_LOC)[1], Object.const_source_location("SCOuter::Parent")[1]
p String.const_source_location(:SECRET_NOT_THERE)
begin
  Object.const_get(:"SCOuter::Child")
rescue NameError => e
  p e.class
end

s = +"hello"
s[/l(l)/, 1] = "L"
p s
s = +""
s[0] = "x"
p s
begin
  (+"abc")[/z/] = "q"
rescue IndexError => e
  p e.message
end
begin
  (+"abc")[-5..-4] = "q"
rescue RangeError => e
  p e.message
end
p ["hi"].pack("P").unpack("P2"), [nil].pack("p").unpack("J")
p "hello".gsub("l") { $~[0].upcase }, $~ && $~.begin(0)
"a1b2".scan(/\d/)
p $~[0]
p "hello"[/l/, -2], "héllo".byterindex(/l/), "x".append_as_bytes(255, "y").bytes
p Integer("0d19", 10), Integer("-0D7", 10)
def scl = caller_locations(0, nil).size > 0
p scl
h = {}.compare_by_identity
h["a"] = 1
p h.select { true }.compare_by_identity?, h.transform_values { 2 }.compare_by_identity?
p({a: 1}.select!.class)
f = proc { |x| x + 1 } >> ->(x) { x * 2 }
p f.lambda?, (method(:p) << proc {}).lambda?
begin
  proc {} >> 1
rescue TypeError => e
  p e.message
end
m = "hello world".match(/(?<w>o)/)
p m.values_at(0..1, 2), m.values_at(1..)
p "B�".encode("US-ASCII", fallback: Hash.new("?")), "aé".encode("ISO-2022-JP", undef: :replace).bytes
p "あい".encode("ISO-2022-JP").bytes.size, "\x79".b.encode("Emacs-Mule")
p(("über".gsub(/\b\w/) { |c| c.upcase }))
