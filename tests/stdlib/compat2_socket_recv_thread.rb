# Socket reads (recv/recvfrom/read/gets/accept) in one green thread must not block the
# others (ruby/spec library/net-ftp: the dummy server thread recv()s on the data socket
# while the client thread has not written yet: 14 files timed out).
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
got = []
t = Thread.new do
  s = srv.accept
  got << s.recv(1024)
  got << s.recvfrom(1024)[0]
  got << s.readpartial(10)
  s.close
end
c = TCPSocket.new("127.0.0.1", port)
sleep 0.05
c.write "one"
sleep 0.05
c.write "two"
sleep 0.05
c.write "three"
t.join(5)
c.close
p got
# read on a listening socket fails at once (net-ftp active mode: sock.read rescue nil)
l = Socket.new(:INET, :STREAM)
l.bind(Addrinfo.tcp("127.0.0.1", 0))
l.listen(1)
begin
  l.read
rescue SystemCallError => e
  p e.class
end
l.close
