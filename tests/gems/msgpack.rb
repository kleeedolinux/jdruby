require "msgpack"
s = { "a" => [1, 2.5, nil, true], "b" => "x" * 40, "c" => { "d" => -1 } }.to_msgpack
p s.bytesize, MessagePack.unpack(s)
pk = MessagePack::Packer.new; pk.write_array_header(2).write(1).write("z"); p pk.to_s
u = MessagePack::Unpacker.new; u.feed_each([3, "q"].to_msgpack + 7.to_msgpack) { |o| p o }
f = MessagePack::Factory.new
f.register_type(1, Symbol, packer: ->(s) { s.to_s }, unpacker: ->(s) { s.to_sym })
p f.load(f.dump(:sym))
p MessagePack.unpack(MessagePack.pack(2**64 - 1))
