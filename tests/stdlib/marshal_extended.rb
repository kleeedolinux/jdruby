# Marshal of objects extended with modules ('e' records) and of the 6.1/7.1-style
# ActiveRecord payloads (activerecord associations/extension_test, marshal_serialization_test).
module Ext1; def hi = :hi1; end
module Ext2; def ho = :ho2; end
class Box; attr_accessor :v; end
b = Box.new
b.v = [1, "x"]
b.extend(Ext1)
b.extend(Ext2)
s = Marshal.dump(b)
p s.bytes.first(12)
r = Marshal.load(s)
p r.singleton_class.ancestors[1, 3], r.hi, r.ho, r.v
a = [1, 2].extend(Ext1)
r = Marshal.load(Marshal.dump(a))
p r, r.hi
st = "str".extend(Ext2)
r = Marshal.load(Marshal.dump(st))
p r, r.ho
h = {a: 1}.extend(Ext1)
p Marshal.load(Marshal.dump(h)).hi
# singleton methods cannot be dumped
o = Object.new
def o.x = 1
p((Marshal.dump(o) rescue [$!.class, $!.message]))
# shared object referenced twice keeps identity
x = Box.new
x.v = "shared"
arr = Marshal.load(Marshal.dump([x, x, x.v, x.v]))
p arr[0].equal?(arr[1]), arr[2].equal?(arr[3]), arr[0].v.equal?(arr[2])
# back-reference to a marshal_dump object from inside its own data (AR Association/@proxy)
class Assoc
  attr_accessor :proxy, :name
  def marshal_dump = [name, proxy]
  def marshal_load(d) = (@name, @proxy = d)
end
class Proxy; attr_accessor :assoc; end
as = Assoc.new; as.name = "projects"; pr = Proxy.new; pr.assoc = as; as.proxy = pr
l = Marshal.load(Marshal.dump(as))
p l.class, l.name, l.proxy.assoc.equal?(l)
