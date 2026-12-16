# Struct#inspect without the name of a struct nested in an anonymous class, Struct#hash
# per class; String#sum(bits) with #to_int; String#each_byte enumerator size
k = Class.new
k.const_set(:Foo, Struct.new(:a))
p k::Foo.new("")
A1 = Struct.new(:x)
p A1.new(1)
p Struct.new(:x).new(1).hash == Struct.new(:y).new(1).hash
p A1.new(1).hash == A1.new(1).hash
p({A1.new(2) => :v}[A1.new(2)])
p "ruby".sum, "ruby".sum(8), "rubinius".sum(23), "ruby".sum(0), "ruby".sum(64)
n = Object.new
def n.to_int = 8
p "hello".sum(n)
s = +"hello"
e = s.each_byte
p e.size
s << "!!"
p e.size, s.bytes.size
