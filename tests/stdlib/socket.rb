require "socket"
require "tmpdir"

p Socket::AF_INET, Socket::SOCK_STREAM, Socket::Constants::SOL_SOCKET
p Socket.gethostname.is_a?(String)
ai = Addrinfo.tcp("127.0.0.1", 80)
p ai, ai.ip_address, ai.ip_port, ai.ipv4?, ai.ipv6?, ai.ipv4_loopback?, ai.afamily
p Addrinfo.udp("::1", 53)
p Addrinfo.unix("/tmp/x.sock"), Addrinfo.unix("/tmp/x.sock").unix_path
sa = Socket.sockaddr_in(8080, "127.0.0.1")
p sa.bytesize, Socket.unpack_sockaddr_in(sa)
p Socket.unpack_sockaddr_un(Socket.sockaddr_un("/tmp/y"))
p Socket.getaddrinfo("127.0.0.1", 80, nil, :STREAM).first
begin
  Addrinfo.getaddrinfo("no-such-host.invalid", 80)
rescue SocketError => e
  p e.class
end

# TCP echo with a server thread
server = TCPServer.new("127.0.0.1", 0)
port = server.addr[1]
p server.addr[0], server.local_address.ip_address
t = Thread.new do
  c = server.accept
  while (line = c.gets)
    c.write("echo: #{line}")
  end
  c.close
  :done
end
c = TCPSocket.new("127.0.0.1", port)
c.puts "hello"
p c.gets
c.write "world\n"
p c.readpartial(100)
p c.peeraddr[0], c.peeraddr[3], c.remote_address.ip_port == port
p c.getsockopt(:SOCKET, :KEEPALIVE).bool
c.setsockopt(Socket::SOL_SOCKET, Socket::SO_KEEPALIVE, true)
p c.getsockopt(Socket::SOL_SOCKET, Socket::SO_KEEPALIVE).bool
c.setsockopt(Socket::IPPROTO_TCP, Socket::TCP_NODELAY, 1)
p c.getsockopt(:TCP, :NODELAY).int
c.close_write
p t.value
p c.read
c.close

# nonblocking accept / read
p server.accept_nonblock(exception: false)
begin
  server.accept_nonblock
rescue IO::WaitReadable => e
  p e.class
end
c2 = Socket.tcp("127.0.0.1", port)
s2 = server.accept
p s2.read_nonblock(10, exception: false)
c2.write("xyz")
p IO.select([s2], nil, nil, 5)&.first&.size
p s2.read_nonblock(10)
p s2.wait_readable(0.01)
c2.close
p s2.read
s2.close
server.close

# threads keep running while one waits on a socket
r, w = UNIXSocket.pair
log = []
t1 = Thread.new { log << :reading; log << r.read(5); }
t2 = Thread.new { 3.times { |i| log << i; Thread.pass }; w.write("12345") }
t1.join; t2.join
p log.include?("12345"), log.first
r.close; w.close

# UNIX sockets
Dir.mktmpdir do |d|
  path = File.join(d, "s.sock")
  us = UNIXServer.new(path)
  th = Thread.new { s = us.accept; s.write(s.gets.upcase); s.close }
  uc = UNIXSocket.new(path)
  uc.puts "unix!"
  p uc.gets, uc.addr[0], uc.peeraddr[1] == path
  th.join
  uc.close; us.close
end

# UDP
u1 = UDPSocket.new
u1.bind("127.0.0.1", 0)
u2 = UDPSocket.new
u2.send("dgram", 0, "127.0.0.1", u1.addr[1])
msg, from = u1.recvfrom(100)
p msg, from[0], from[3]
p u1.recvfrom_nonblock(10, exception: false)
u1.close; u2.close

begin
  TCPSocket.new("127.0.0.1", port)
rescue Errno::ECONNREFUSED => e
  p e.class
end
p Socket::Option.int(:INET, :SOCKET, :KEEPALIVE, 1).int
