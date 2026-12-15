require "msgpack"

obj = { "a" => [1, -2, 3.5, nil, true, false, "str", "é", :sym.to_s], "b" => { "c" => 2**40 }, "big" => 2**64 - 1, "neg" => -(2**63) }
packed = obj.to_msgpack
p packed.bytesize, packed.encoding
p MessagePack.unpack(packed)
p MessagePack.pack([1, 2, 3]).bytes
p MessagePack.unpack("\x93\x01\x02\x03".b)
p MessagePack.unpack(MessagePack.pack("x" * 300)).size
pk = MessagePack::Packer.new
pk.write_array_header(2).write(1).write("two")
p MessagePack.unpack(pk.to_s)
u = MessagePack::Unpacker.new
u.feed_each(MessagePack.pack(1) + MessagePack.pack([2]) + MessagePack.pack({ "k" => "v" })) { |o| p o }
f = MessagePack::Factory.new
class Pt
  attr_reader :x, :y
  def initialize(x, y) = (@x, @y = x, y)
  def to_msgpack_ext = [x, y].pack("l>l>")
  def self.from_msgpack_ext(d) = new(*d.unpack("l>l>"))
end
f.register_type(1, Pt, packer: :to_msgpack_ext, unpacker: :from_msgpack_ext)
pt = f.load(f.dump(Pt.new(3, -4)))
p [pt.class, pt.x, pt.y]
p MessagePack.unpack(MessagePack.pack(1.0e300)), MessagePack.unpack(MessagePack.pack(-0.5))
begin
  MessagePack.unpack("\xc1".b)
rescue => e
  p e.class.ancestors.include?(MessagePack::UnpackError) || e.class
end
big = (1..1000).map { |i| { "i" => i, "s" => "v#{i}", "l" => [i, i * 2] } }
p MessagePack.unpack(MessagePack.pack(big)) == big
p MessagePack::Timestamp rescue p :no_ts
