require "nio"
require "socket"
sel = NIO::Selector.new
a, b = UNIXSocket.pair
m = sel.register(a, :r)
b.write "hi"
sel.select(1) { |mon| p mon.readable?, mon.io.read_nonblock(10) }
p sel.select(0.05)
m.close; p sel.empty?
p NIO::ByteBuffer.new(8).tap { _1 << "abc" }.position
