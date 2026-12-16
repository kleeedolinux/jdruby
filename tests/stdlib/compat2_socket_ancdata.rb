# Socket::AncillaryData, the rest of Socket::Constants, Socket.gethostbyname
# (ruby/spec library/socket/ancillarydata 9 files, socket/gethostbyname).
require "socket"
d = Socket::AncillaryData.new(:INET, :IP, :RECVTTL, "ugh")
p [d.family, d.level, d.type, d.data] == [Socket::AF_INET, Socket::IPPROTO_IP, Socket::IP_RECVTTL, "ugh"]
p Socket::AncillaryData.new("INET", "IPPROTO_IP", "RECVTTL", "x").type == Socket::IP_RECVTTL
p Socket::AncillaryData.new(:INET, :SOCKET, :RIGHTS, "").type == Socket::SCM_RIGHTS
p Socket::AncillaryData.new(:INET, :TCP, :CORK, "").type == Socket::TCP_CORK
[[:INET, :SOCKET, :RECVTTL], [:INET, :IP, :MOO], [:UNIX, :IP, :RECVTTL]].each do |a|
  Socket::AncillaryData.new(*a, "")
rescue SocketError => e
  p e.class
end
begin
  Socket::AncillaryData.new(:INET, :IGMP, "1", "")
rescue TypeError => e
  p e.class
end
p Socket::AncillaryData.int(:UNIX, :SOCKET, :RIGHTS, 4).int
r = Socket::AncillaryData.unix_rights(STDOUT, STDERR)
p r.data.unpack("I*") == [1, 2], r.unix_rights == [STDOUT, STDERR], Socket::AncillaryData.new(:UNIX, :SOCKET, :RIGHTS, "").unix_rights
pk = Socket::AncillaryData.ip_pktinfo(Addrinfo.ip("127.0.0.1"), 4, Addrinfo.ip("127.0.0.2"))
a, i, s = pk.ip_pktinfo
p [a.ip_address, i, s.ip_address, pk.type == Socket::IP_PKTINFO]
p6 = Socket::AncillaryData.ipv6_pktinfo(Addrinfo.ip("::1"), 7)
p [p6.ipv6_pktinfo_addr.ip_address, p6.ipv6_pktinfo_ifindex]
p Socket::AncillaryData.new(:INET, :IP, :TTL, "").cmsg_is?(:IP, :TTL)
p Socket::IPV6_CHECKSUM, Socket::SO_PRIORITY, Socket::IFF_UP, Socket::Constants::MSG_MORE
p Socket.gethostbyname("<broadcast>"), Socket.gethostbyname("127.0.0.1")[0, 3]
