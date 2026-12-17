require "socket"
# compat10: socket argument conversion, EOF and Addrinfo details as CRuby's ext/socket

p Addrinfo.new(Socket.sockaddr_in(80, "127.0.0.1")).pfamily
p Addrinfo.tcp("127.0.0.1", 80).marshal_dump
p Addrinfo.unix("foo").marshal_dump
p Addrinfo.new(Socket.sockaddr_in(80, "127.0.0.1")).marshal_dump
p Addrinfo.udp("::1", 5).marshal_dump
m = Marshal.load(Marshal.dump(Addrinfo.tcp("127.0.0.1", 80)))
p [m.ip_address, m.ip_port, m.pfamily, m.socktype, m.protocol]
p Addrinfo.new(["AF_INET", 0, "", ""]).to_sockaddr == Socket.sockaddr_in(0, "")
p Socket.unpack_sockaddr_in(Socket.sockaddr_in(0, ""))
p Addrinfo.ip("::192.168.1.1").ipv6_to_ipv4&.ip_address
begin
  Addrinfo.new(["AF_INET", 80, "127.0.0.1", "127.0.0.1"], nil, nil, Socket::IPPROTO_ICMP)
  p :no_error
rescue SocketError => e
  p e.class
end
p Socket::Constants.const_defined?(:SOCK_DGRAM, false)

o = Socket::Option.linger(0, 5)
p o.linger, Socket::Option.linger(false, 0).inspect
[-> { o.int }, -> { o.bool }, -> { Socket::Option.int(:INET, :IP, :TTL, 4).linger }].each do |l|
  l.call
rescue TypeError => e
  p e.class
end

srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
c = TCPSocket.new("127.0.0.1", port)
s = srv.accept
p srv.inspect.sub(/fd \d+/, "fd N").sub(/\d+>\z/, "P>")
[[-> { s.shutdown(666) }], [-> { s.shutdown(:Nope) }], [-> { s.shutdown(Object.new) }],
 [-> { s.addr(:cats) }], [-> { s.setsockopt(nil, :REUSEADDR, true) }],
 [-> { s.setsockopt(Socket::Option.bool(:INET, :SOCKET, :REUSEADDR, true), :REUSEADDR) }],
 [-> { s.setsockopt(:SOCKET, :SNDBUF, nil) }]].each do |(l)|
  l.call
  p :no_error
rescue StandardError => e
  p e.class
end
name = Object.new
def name.to_str = "REUSEADDR"
p s.setsockopt("SOCKET", name, true)
p s.getsockopt(:UDP, :CORK).class rescue p $!.class
msg = Object.new
def msg.to_str = "hello"
p c.send(msg, 0)
buf = "".encode("ISO-8859-1")
s.recv(5, 0, buf)
p [buf, buf.encoding]
c.close
p s.recv(10), s.recvmsg(10)
s.close
srv.close

a, b = Socket.pair(:UNIX, :STREAM)
p a.class
a.close; b.close
p UNIXSocket.pair { |x, y| [x.class, y.class] }
p Socket.pair(:UNIX, :STREAM) { :result }
fam = Object.new
def fam.to_str = "UNIX"
x, y = Socket.pair(fam, :STREAM)
p x.class
x.close; y.close
p Socket.do_not_reverse_lookup == BasicSocket.do_not_reverse_lookup
begin
  Socket.getnameinfo(["AF_INET"])
rescue ArgumentError => e
  p e.class
end
