require "nio"
require "socket"
server = TCPServer.new("127.0.0.1", 0)
sock = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
peer = server.accept
peer << "Xdata"
peer.flush
sock.read(1)
sel = NIO::Selector.new
p sel.backend
m = sel.register(sock, :r)
r = sel.select(1)
p r&.size
p m.readiness
s2 = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
p2 = server.accept
m2 = sel.register(s2, :rw)
p2 << "x"
sleep 0.1
p sel.select(1)&.size
p m2.readiness
