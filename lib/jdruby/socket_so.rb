# frozen_string_literal: false
# jdruby's "socket.so": the classes CRuby's ext/socket defines in C, written in
# Ruby over the syscall primitives of module JDSock (crates/jdruby-core/src/socket.rs).
# The reference's socket.rb is loaded on top of this (Addrinfo#connect, Socket.tcp, ...).

class SocketError < StandardError; end

class IO
  class EINPROGRESSWaitWritable < Errno::EINPROGRESS
    include IO::WaitWritable
  end unless const_defined?(:EINPROGRESSWaitWritable)
end

class BasicSocket < IO
  IO_READ_NONBLOCK = IO.instance_method(:read_nonblock)
  IO_WRITE_NONBLOCK = IO.instance_method(:write_nonblock)
  private_constant :IO_READ_NONBLOCK, :IO_WRITE_NONBLOCK

  @do_not_reverse_lookup = true
  class << self
    # one process-wide flag (CRuby's static do_not_reverse_lookup), whatever the subclass
    def do_not_reverse_lookup = BasicSocket.instance_variable_get(:@do_not_reverse_lookup)
    def do_not_reverse_lookup=(v)
      BasicSocket.instance_variable_set(:@do_not_reverse_lookup, v)
    end

    # Socket.pair / UNIXSocket.pair with a block: yield, then close both (errors from close ignored)
    def __pair_yield(socks)
      return socks unless block_given?
      begin
        yield(*socks)
      ensure
        socks.each { |s| s.close unless s.closed? rescue nil }
      end
    end

    def for_fd(fd)
      s = allocate
      s.__send__(:__init_fd, fd)
      s
    end
  end

  def __init_fd(fd)
    IO.instance_method(:initialize).bind_call(self, fd, "r+")
    self.sync = true
    binmode
    @do_not_reverse_lookup = BasicSocket.do_not_reverse_lookup
    self
  end
  private :__init_fd

  def __noblock_warn
    n = self.class.name
    warn "#{n}::new() does not take block; use #{n}::open() instead", uplevel: 2
  end
  private :__noblock_warn

  attr_writer :do_not_reverse_lookup
  def do_not_reverse_lookup = @do_not_reverse_lookup

  # rsock_*_arg: Integer as is; Symbol, String or #to_str (which must return a String) by name
  def self.__argname(x)
    case x
    when Symbol then x.to_s
    when String then x
    else
      raise TypeError, "no implicit conversion of #{x.nil? ? "nil" : x.class} into Integer" unless x.respond_to?(:to_str)
      s = x.to_str
      raise TypeError, "can't convert #{x.class} to String (#{x.class}#to_str gives #{s.class})" unless s.is_a?(String)
      s
    end
  end

  # rsock_revlookup_flag
  def self.__revlookup(rl, default)
    case rl
    when nil then default
    when true, :hostname then true
    when false, :numeric then false
    else raise ArgumentError, "invalid reverse_lookup flag: #{rl.inspect}"
    end
  end

  def self.__level(l)
    return l if l.is_a?(Integer)
    n = __argname(l).upcase
    case n
    when "SOCKET", "SOL_SOCKET" then Socket::SOL_SOCKET
    when "IP", "IPPROTO_IP" then Socket::IPPROTO_IP
    when "IPV6", "IPPROTO_IPV6" then Socket::IPPROTO_IPV6
    when "TCP", "IPPROTO_TCP" then Socket::IPPROTO_TCP
    when "UDP", "IPPROTO_UDP" then Socket::IPPROTO_UDP
    else raise SocketError, "unknown protocol level: #{l}"
    end
  end

  def self.__optname(level, o)
    return o if o.is_a?(Integer)
    n = __argname(o).upcase
    pre = case level
          when Socket::SOL_SOCKET then "SO_"
          when Socket::IPPROTO_TCP then "TCP_"
          when Socket::IPPROTO_UDP then "UDP_"
          when Socket::IPPROTO_IPV6 then "IPV6_"
          when Socket::IPPROTO_IP then "IP_"
          else ""
          end
    n = pre + n unless n.start_with?(pre)
    Socket.const_defined?(n) ? Socket.const_get(n) : raise(SocketError, "unknown socket level option name: #{o}")
  end

  def setsockopt(*args)
    if args.size == 1
      opt = args[0]
      level, optname, optval = opt.level, opt.optname, opt.data
    elsif args.size == 3
      level, optname, optval = args
    else
      raise ArgumentError, "wrong number of arguments (given #{args.size}, expected 1 or 3)"
    end
    level = BasicSocket.__level(level)
    optname = BasicSocket.__optname(level, optname)
    data = case optval
           when true then [1].pack("i")
           when false then [0].pack("i")
           when Integer then [optval].pack("i")
           when nil then raise TypeError, "no implicit conversion of nil into String"
           else optval.to_str
           end
    JDSock.setsockopt(fileno, level, optname, data)
    0
  end

  def getsockopt(level, optname)
    level = BasicSocket.__level(level)
    optname = BasicSocket.__optname(level, optname)
    Socket::Option.new(local_address.afamily, level, optname, JDSock.getsockopt(fileno, level, optname))
  end

  def getsockname = JDSock.getsockname(fileno)
  def getpeername = JDSock.getpeername(fileno)

  def local_address
    Addrinfo.__sock(getsockname, __socktype)
  end

  def remote_address
    Addrinfo.__sock(getpeername, __socktype)
  end

  def __socktype
    JDSock.getsockopt(fileno, Socket::SOL_SOCKET, Socket::SO_TYPE).unpack1("i")
  end
  private :__socktype

  def getpeereid
    # CRuby: a NoMethodError for sockets that are not AF_UNIX
    raise NoMethodError.new("undefined method 'getpeereid' for an instance of #{self.class}", :getpeereid) unless (getsockname.unpack1("S") rescue nil) == Socket::AF_UNIX
    d = JDSock.getsockopt(fileno, Socket::SOL_SOCKET, Socket::SO_PEERCRED)
    _pid, uid, gid = d.unpack("iII")
    [uid, gid]
  end

  def shutdown(how = Socket::SHUT_RDWR)
    if how.is_a?(Integer)
      raise ArgumentError, "'how' should be either :SHUT_RD, :SHUT_WR, :SHUT_RDWR" unless (0..2).cover?(how)
    else
      n = BasicSocket.__argname(how)
      how = { "RD" => 0, "SHUT_RD" => 0, "WR" => 1, "SHUT_WR" => 1, "RDWR" => 2, "SHUT_RDWR" => 2 }.fetch(n) do
        raise SocketError, "unknown shutdown argument: #{n}"
      end
    end
    JDSock.shutdown(fileno, how)
    0
  end

  def close_read
    return nil if @__rd_closed
    JDSock.shutdown(fileno, 0) rescue nil
    @__rd_closed = true
    super
  end

  # recv*(2) returning 0 bytes on a stream socket is EOF: nil (rsock_s_recvfrom)
  def __eof?(d, len)
    d.empty? && len.to_i > 0 && __socktype == Socket::SOCK_STREAM
  end
  private :__eof?

  def __fill(str, d)
    return d unless str
    enc = str.encoding
    str.replace(d).force_encoding(enc)
  end
  private :__fill

  def close_write
    flush
    JDSock.shutdown(fileno, 1) rescue nil
    super rescue nil
    nil
  end

  def send(mesg, flags = 0, dest = nil)
    dest = dest.to_sockaddr if dest.is_a?(Addrinfo)
    flush
    mesg = mesg.to_str unless mesg.is_a?(String)
    # a full send buffer waits like any blocking IO (the other threads keep running)
    # (CRuby's sockets are O_NONBLOCK: one send(2), waiting only while nothing can be sent)
    loop do
      r = JDSock.send(fileno, mesg, flags, dest, true)
      return r unless r == :wait_writable
      wait_writable
    end
  end

  def recv(len, flags = 0, str = nil)
    d = __rbuf_take(len) || JDSock.recv(fileno, len, flags, false)[0]
    return nil if __eof?(d, len)
    __fill(str, d)
  end

  # bytes already buffered by IO#gets/read are delivered first
  def __rbuf_take(len)
    return nil unless respond_to?(:__buffered_bytes, true)
    __buffered_bytes(len)
  end
  private :__rbuf_take

  def __recv_nonblock(len, flag, str, exception)
    r = JDSock.recv(fileno, len, flag, true)
    if r == :wait_readable
      return :wait_readable unless exception
      raise IO::EAGAINWaitReadable, "Resource temporarily unavailable - recvfrom(2) would block"
    end
    return nil if __eof?(r[0], len)
    __fill(str, r[0])
  end
  private :__recv_nonblock

  def __read_nonblock(len, str, exception)
    IO_READ_NONBLOCK.bind_call(self, len, str, exception: exception)
  end
  private :__read_nonblock

  def __write_nonblock(buf, exception)
    IO_WRITE_NONBLOCK.bind_call(self, buf, exception: exception)
  end
  private :__write_nonblock

  def __sendmsg(mesg, flags, dest, _controls)
    send(mesg, flags, dest)
  end
  private :__sendmsg

  def __sendmsg_nonblock(mesg, flags, dest, _controls, exception)
    dest = dest.to_sockaddr if dest.is_a?(Addrinfo)
    r = JDSock.send(fileno, mesg.to_s, flags, dest, true)
    if r == :wait_writable
      return r unless exception
      raise IO::EAGAINWaitWritable, "Resource temporarily unavailable - sendmsg(2) would block"
    end
    r
  end
  private :__sendmsg_nonblock

  def __recvmsg(dlen, flags, _clen, _scm)
    d, sa = JDSock.recv(fileno, dlen || 65536, flags, false)
    return nil if __eof?(d, dlen || 65536)
    [d, Addrinfo.__sock(sa || "", __socktype), 0]
  end
  private :__recvmsg

  def __recvmsg_nonblock(dlen, flags, _clen, _scm, exception)
    r = JDSock.recv(fileno, dlen || 65536, flags, true)
    if r == :wait_readable
      return r unless exception
      raise IO::EAGAINWaitReadable, "Resource temporarily unavailable - recvmsg(2) would block"
    end
    return nil if __eof?(r[0], dlen || 65536)
    [r[0], Addrinfo.__sock(r[1] || "", __socktype), 0]
  end
  private :__recvmsg_nonblock
end

class Socket < BasicSocket
  class ResolutionError < SocketError
    attr_reader :error_code
  end

  module Constants
    # own constants, not inherited (ruby/spec: Socket::Constants.const_defined?(n, false))
    JDSock::Constants.constants.each { |c| const_set(c, JDSock::Constants.const_get(c)) }
  end
  include Constants
  JDSock::Constants.constants.each { |c| const_set(c, JDSock::Constants.const_get(c)) }
  { "INET" => AF_INET, "INET6" => AF_INET6, "UNIX" => AF_UNIX, "UNSPEC" => AF_UNSPEC }.each do |k, v|
    const_set("PF_#{k}", v)
    Constants.const_set("PF_#{k}", v)
  end
  AF_LOCAL = PF_LOCAL = AF_UNIX
  Constants::AF_LOCAL = Constants::PF_LOCAL = AF_UNIX

  def self.__family(f)
    return AF_UNSPEC if f.nil?
    return f if f.is_a?(Integer)
    n = BasicSocket.__argname(f).upcase
    n = n.sub(/\A(AF_|PF_)/, "")
    { "INET" => AF_INET, "INET6" => AF_INET6, "UNIX" => AF_UNIX, "LOCAL" => AF_UNIX, "UNSPEC" => AF_UNSPEC }.fetch(n) do
      raise SocketError, "unknown socket domain: #{f}"
    end
  end

  def self.__socktype(t)
    return 0 if t.nil?
    return t if t.is_a?(Integer)
    n = BasicSocket.__argname(t).upcase.sub(/\ASOCK_/, "")
    { "STREAM" => SOCK_STREAM, "DGRAM" => SOCK_DGRAM, "RAW" => SOCK_RAW, "SEQPACKET" => SOCK_SEQPACKET }.fetch(n) do
      raise SocketError, "unknown socket type: #{t}"
    end
  end

  def initialize(domain, type, protocol = 0)
    fd = JDSock.socket(Socket.__family(domain), Socket.__socktype(type), protocol)
    __send__(:__init_fd, fd)
  end

  def self.socketpair(domain, type, protocol = 0, &blk)
    a, b = JDSock.socketpair(__family(domain), __socktype(type), protocol)
    BasicSocket.__pair_yield([for_fd(a), for_fd(b)], &blk)
  end
  class << self
    alias pair socketpair
  end

  def bind(addr)
    addr = addr.to_sockaddr if addr.is_a?(Addrinfo)
    JDSock.bind(fileno, addr, "bind(2) for #{Addrinfo.new(addr).inspect_sockaddr}")
    0
  end

  def listen(backlog = SOMAXCONN)
    JDSock.listen(fileno, backlog)
    0
  end

  def connect(addr)
    addr = addr.to_sockaddr if addr.is_a?(Addrinfo)
    JDSock.connect(fileno, addr, false, "connect(2) for #{Addrinfo.new(addr).inspect_sockaddr}")
    0
  end

  def __connect_nonblock(addr, exception)
    addr = addr.to_sockaddr if addr.is_a?(Addrinfo)
    r = JDSock.connect(fileno, addr, true, "connect(2) for #{Addrinfo.new(addr).inspect_sockaddr}")
    if r == :wait_writable
      return r unless exception
      raise IO::EINPROGRESSWaitWritable, "Operation now in progress - connect(2) would block"
    end
    0
  rescue Errno::EISCONN
    raise if exception
    0
  end
  private :__connect_nonblock

  def accept
    fd, sa = JDSock.accept(fileno, false)
    [Socket.for_fd(fd), Addrinfo.__sock(sa, SOCK_STREAM)]
  end

  def __accept_nonblock(exception)
    r = JDSock.accept(fileno, true)
    if r == :wait_readable
      return r unless exception
      raise IO::EAGAINWaitReadable, "Resource temporarily unavailable - accept(2) would block"
    end
    [Socket.for_fd(r[0]), Addrinfo.__sock(r[1], SOCK_STREAM)]
  end
  private :__accept_nonblock

  def sysaccept
    fd, sa = JDSock.accept(fileno, false)
    [fd, Addrinfo.__sock(sa, SOCK_STREAM)]
  end

  def recvfrom(len, flags = 0)
    d, sa = JDSock.recv(fileno, len, flags, false)
    return nil if __eof?(d, len)
    [d, sa ? Addrinfo.__sock(sa, __socktype) : nil]
  end

  def __recvfrom_nonblock(len, flag, str, exception)
    r = JDSock.recv(fileno, len, flag, true)
    if r == :wait_readable
      return r unless exception
      raise IO::EAGAINWaitReadable, "Resource temporarily unavailable - recvfrom(2) would block"
    end
    return nil if __eof?(r[0], len)
    [__fill(str, r[0]), r[1] ? Addrinfo.__sock(r[1], __socktype) : nil]
  end
  private :__recvfrom_nonblock

  @tcp_fast_fallback = false
  class << self
    attr_accessor :tcp_fast_fallback
  end

  def self.gethostname = JDSock.gethostname

  def self.sockaddr_in(port, host)
    host = "0.0.0.0" if host == ""
    host = "255.255.255.255" if host == "<broadcast>"
    r = JDSock.getaddrinfo(host, port, AF_UNSPEC, 0, 0, 0)
    r.first[3]
  end

  # rb_getaddrinfo: node/service conversion and, inside a non-blocking Fiber with a scheduler
  # that implements #address_resolve, resolution through the scheduler (only the numeric
  # addresses it returns are kept; none -> SocketError without resolving the host itself)
  def self.__gai(node, service, fam, st, pr, flags)
    node = BasicSocket.__argname(node) unless node.nil? || node.is_a?(String)
    service = service.to_str if !service.nil? && !service.is_a?(String) && !service.is_a?(Integer) && service.respond_to?(:to_str)
    if node && !node.empty? && (s = Fiber.scheduler) && s.respond_to?(:address_resolve) && !Fiber.blocking? &&
       (JDSock.getaddrinfo(node, nil, AF_UNSPEC, 0, 0, AI_NUMERICHOST) rescue nil).nil?
      addrs = s.address_resolve(node)
      raise ResolutionError, "getaddrinfo: Name or service not known" if addrs.nil? || addrs.empty?
      r = addrs.flat_map { |a| (JDSock.getaddrinfo(a, service, fam, st, pr, flags | AI_NUMERICHOST) rescue []) }
      raise ResolutionError, "getaddrinfo: Name or service not known" if r.empty?
      return r
    end
    JDSock.getaddrinfo(node, service, fam, st, pr, flags)
  end
  class << self
    alias pack_sockaddr_in sockaddr_in
  end

  def self.unpack_sockaddr_in(sa)
    sa = sa.to_sockaddr if sa.is_a?(Addrinfo)
    ai = Addrinfo.new(sa)
    raise ArgumentError, "not an AF_INET/AF_INET6 sockaddr" unless ai.ip?
    [ai.ip_port, ai.ip_address]
  end

  def self.sockaddr_un(path)
    raise ArgumentError, "too long unix socket path (#{path.bytesize} bytes given but 108 bytes max)" if path.bytesize > 108
    [AF_UNIX].pack("S") + path.b + ("\0" * (108 - path.bytesize))
  end
  class << self
    alias pack_sockaddr_un sockaddr_un
  end

  def self.unpack_sockaddr_un(sa)
    sa = sa.to_sockaddr if sa.is_a?(Addrinfo)
    ai = Addrinfo.new(sa)
    raise ArgumentError, "not an AF_UNIX sockaddr" unless ai.unix?
    ai.unix_path
  end

  def self.getaddrinfo(host, service, family = nil, socktype = nil, protocol = nil, flags = nil, reverse_lookup = nil)
    rl = BasicSocket.__revlookup(reverse_lookup, !BasicSocket.do_not_reverse_lookup)
    __gai(host, service, __family(family), __socktype(socktype), protocol || 0, flags || 0).map do |fam, st, pr, sa, _|
      ai = Addrinfo.new(sa, fam, st, pr)
      name = ai.ip_address
      if rl
        name = (JDSock.getnameinfo(sa, 0)[0] rescue name)
      end
      [fam == AF_INET6 ? "AF_INET6" : "AF_INET", ai.ip_port, name, ai.ip_address, fam, st, pr]
    end
  end

  def self.getnameinfo(sa, flags = 0)
    if sa.is_a?(Array)
      raise ArgumentError, "array size should be 3 or 4, #{sa.size} given" unless sa.size == 3 || sa.size == 4
      fam, port, host = sa
      sa = Addrinfo.getaddrinfo(sa[3] || host, port, fam.nil? ? nil : __family(fam)).first.to_sockaddr
    end
    sa = sa.to_sockaddr if sa.is_a?(Addrinfo)
    JDSock.getnameinfo(sa, flags)
  end

  # deprecated gethostbyname(3)-style lookups (CRuby socket.c sock_s_gethostbyname/addr)
  def self.gethostbyname(host)
    warn "Socket.gethostbyname is deprecated; use Addrinfo.getaddrinfo instead.", uplevel: 1
    host = host.to_s
    return ["255.255.255.255", [], AF_INET, "\xFF\xFF\xFF\xFF".b] if host == "<broadcast>"
    return ["0.0.0.0", [], AF_INET, "\0\0\0\0".b] if host == "<any>"
    res = JDSock.getaddrinfo(host, nil, AF_UNSPEC, SOCK_STREAM, 0, AI_CANONNAME)
    raise SocketError, "getaddrinfo: Name or service not known" if res.empty?
    fam = res[0][0]
    name = res[0][4] || host
    addrs = res.select { |f, *| f == fam }.map do |f, _, _, sa, _|
      f == AF_INET6 ? sa.byteslice(8, 16) : sa.byteslice(4, 4)
    end
    [name, [], fam, *addrs.uniq]
  end

  def self.gethostbyaddr(addr, family = nil)
    warn "Socket.gethostbyaddr is deprecated; use Addrinfo#getnameinfo instead.", uplevel: 1
    addr = addr.to_str
    fam = family.nil? ? (addr.bytesize == 16 ? AF_INET6 : AF_INET) : __family(family)
    sa = if fam == AF_INET6 && addr.bytesize == 16
           [AF_INET6, 0, 0].pack("SnN") + addr + ("\0" * 4)
         elsif fam == AF_INET && addr.bytesize == 4
           [AF_INET, 0].pack("Sn") + addr + ("\0" * 8)
         else
           raise SocketError, "unknown address family / address length"
         end
    name = JDSock.getnameinfo(sa, NI_NAMEREQD)[0]
    [name, [], fam, addr]
  rescue SystemCallError
    raise SocketError, "host not found"
  end

  SERVICES = { "http" => 80, "https" => 443, "ftp" => 21, "ssh" => 22, "smtp" => 25, "domain" => 53, "telnet" => 23, "pop3" => 110, "imap" => 143 }.freeze
  private_constant :SERVICES

  def self.getservbyname(name, proto = "tcp")
    r = JDSock.getaddrinfo(nil, name, AF_INET, proto.to_s == "udp" ? SOCK_DGRAM : SOCK_STREAM, 0, 0) rescue nil
    return Addrinfo.new(r[0][3]).ip_port if r && !r.empty?
    SERVICES.fetch(name) { raise SocketError, "no such service #{name}/#{proto}" }
  end

  def self.getservbyport(port, proto = "tcp")
    sa = [AF_INET, port, 0, 0].pack("SnNQ")
    s = JDSock.getnameinfo(sa, proto.to_s == "udp" ? NI_DGRAM : 0)[1]
    raise SocketError, "no such service for port #{port}/#{proto}" if s == port.to_s
    s
  end

  def self.ip_address_list
    JDSock.ifaddrs.map { |_, sa| Addrinfo.new(sa) }
  end

  # Socket::Ifaddr (ext/socket/ifaddr.c), one per interface address (AF_INET/AF_INET6)
  class Ifaddr
    attr_reader :name, :ifindex, :flags, :addr, :netmask
    def initialize(name, addr, flags, netmask, ifindex)
      @name, @flags, @ifindex = name, flags, ifindex
      @addr = Addrinfo.new(addr)
      @netmask = netmask && Addrinfo.new(netmask)
    end
    def broadaddr = nil
    def dstaddr = nil
    def inspect = "#<Socket::Ifaddr #{@name} #{@addr.inspect_sockaddr}>"
  end

  def self.getifaddrs
    JDSock.ifaddrs.map { |e| Ifaddr.new(*e) }
  end

  class Option
    attr_reader :family, :level, :optname, :data
    def initialize(family, level, optname, data)
      @family = Socket.__family(family)
      @level = BasicSocket.__level(level)
      @optname = BasicSocket.__optname(@level, optname)
      @data = data
    end
    alias to_s data
    def self.int(family, level, optname, i) = new(family, level, optname, [i].pack("i"))
    def self.bool(family, level, optname, b) = new(family, level, optname, [b ? 1 : 0].pack("i"))
    def self.linger(onoff, secs)
      onoff = onoff.is_a?(Integer) ? onoff : (onoff ? 1 : 0)
      new(:UNSPEC, :SOCKET, :LINGER, [onoff, secs].pack("ii"))
    end
    def int
      raise TypeError, "size differ.  expected as sizeof(int)=4 but #{@data.bytesize}" unless @data.bytesize == 4
      @data.unpack1("i")
    end
    def bool
      raise TypeError, "size differ.  expected as sizeof(int)=4 but #{@data.bytesize}" unless @data.bytesize == 4 || @data.bytesize == 1
      v = @data.bytesize == 4 ? @data.unpack1("i") : @data.unpack1("C")
      v != 0
    end
    def linger
      raise TypeError, "linger socket option expected" unless @level == Socket::SOL_SOCKET && @optname == Socket::SO_LINGER
      raise TypeError, "size differ.  expected as sizeof(struct linger)=8 but #{@data.bytesize}" unless @data.bytesize == 8
      a, b = @data.unpack("ii")
      [a != 0, b]
    end
    def unpack(fmt) = @data.unpack(fmt)
    def inspect
      name = Socket.constants.grep(/\A(SO|TCP|IP|IPV6)_/).find { |c| Socket.const_get(c) == @optname && c.to_s.start_with?({ Socket::SOL_SOCKET => "SO_", Socket::IPPROTO_TCP => "TCP_", Socket::IPPROTO_IP => "IP_", Socket::IPPROTO_IPV6 => "IPV6_" }[@level] || "?") }
      fam = { Socket::AF_INET => "INET", Socket::AF_INET6 => "INET6", Socket::AF_UNIX => "UNIX" }[@family] || "UNSPEC"
      lvl = { Socket::SOL_SOCKET => "SOCKET", Socket::IPPROTO_TCP => "TCP", Socket::IPPROTO_IP => "IP", Socket::IPPROTO_IPV6 => "IPV6" }[@level] || @level.to_s
      val = if @level == Socket::SOL_SOCKET && @optname == Socket::SO_LINGER && @data.bytesize == 8
              on, secs = @data.unpack("ii")
              "#{on == 0 ? "off" : "on"} #{secs}sec"
            else
              @data.bytesize == 4 ? int.to_s : @data.inspect
            end
      "#<Socket::Option: #{fam} #{lvl} #{name ? name.to_s.sub(/\A[A-Z0-9]+_/, "") : @optname} #{val}>"
    end
  end

  # Control message for sendmsg/recvmsg (CRuby ext/socket/ancdata.c). Family, level and
  # type are Integers or names (Symbol/String/#to_str) resolved like rsock_family_arg,
  # rsock_level_arg and rsock_cmsg_type_arg.
  class AncillaryData
    attr_reader :family, :level, :type, :data

    def self.__name(x)
      case x
      when Symbol then x.to_s
      when String then x
      else
        raise TypeError, "no implicit conversion of #{x.class} into Integer" unless x.respond_to?(:to_str)
        x.to_str
      end
    end

    def self.__family(f)
      return f if f.is_a?(Integer)
      n = __name(f).sub(/\A(AF_|PF_)/, "")
      Socket.const_defined?("AF_#{n}") ? Socket.const_get("AF_#{n}") : raise(SocketError, "unknown protocol family: #{n}")
    end

    def self.__level(family, l)
      return l if l.is_a?(Integer)
      n = __name(l)
      return Socket::SOL_SOCKET if n == "SOCKET" || n == "SOL_SOCKET"
      if family == Socket::AF_INET || family == Socket::AF_INET6
        n = n.sub(/\AIPPROTO_/, "")
        return Socket.const_get("IPPROTO_#{n}") if Socket.const_defined?("IPPROTO_#{n}")
      end
      raise SocketError, "unknown protocol level: #{n}"
    end

    PREFIX = { Socket::SOL_SOCKET => "SCM_", Socket::IPPROTO_IP => "IP_", Socket::IPPROTO_IPV6 => "IPV6_",
               Socket::IPPROTO_TCP => "TCP_", Socket::IPPROTO_UDP => "UDP_" }.freeze
    private_constant :PREFIX

    def self.__type(family, level, t)
      return t if t.is_a?(Integer)
      pre = PREFIX[level]
      pre = nil if pre && pre != "SCM_" && family != Socket::AF_INET && family != Socket::AF_INET6
      raise TypeError, "no implicit conversion of #{t.class} into Integer" unless pre
      n = __name(t)
      n = n.delete_prefix(pre)
      Socket.const_defined?("#{pre}#{n}") ? Socket.const_get("#{pre}#{n}") : raise(SocketError, "unknown control message type: #{n}")
    end

    def initialize(family, level, type, data)
      @family = AncillaryData.__family(family)
      @level = AncillaryData.__level(@family, level)
      @type = AncillaryData.__type(@family, @level, type)
      @data = String.try_convert(data) || AncillaryData.__name(data)
      @unix_rights = nil
    end

    def cmsg_is?(level, type)
      l = AncillaryData.__level(@family, level)
      t = AncillaryData.__type(@family, l, type)
      @level == l && @type == t
    end

    def self.int(family, level, type, i) = new(family, level, type, [Integer(i)].pack("i"))

    def int
      raise TypeError, "size differ.  expected as sizeof(int)=4 but #{@data.bytesize}" unless @data.bytesize == 4
      @data.unpack1("i")
    end

    def self.unix_rights(*ios)
      fds = ios.map do |io|
        raise TypeError, "IO expected" unless io.respond_to?(:to_io)
        io.to_io.fileno
      end
      d = new(:UNIX, :SOCKET, :RIGHTS, fds.pack("i*"))
      d.instance_variable_set(:@unix_rights, ios.map(&:to_io))
      d
    end

    def unix_rights
      raise TypeError, "SCM_RIGHTS ancillary data expected" unless @level == Socket::SOL_SOCKET && @type == Socket::SCM_RIGHTS
      @unix_rights
    end

    def self.__in_addr(ai)
      ai = Addrinfo.ip(ai) if ai.is_a?(String)
      ai.ip_address.split(".").map(&:to_i).pack("C4")
    end

    def self.__sockaddr4(b) = [Socket::AF_INET, 0].pack("Sn") + b + ("\0" * 8)
    def self.__sockaddr6(b) = [Socket::AF_INET6, 0, 0].pack("SnN") + b + ("\0" * 4)

    def self.ip_pktinfo(addr, ifindex, spec_dst = addr)
      new(:INET, :IP, :PKTINFO, [ifindex].pack("i") + __in_addr(spec_dst) + __in_addr(addr))
    end

    def ip_pktinfo
      raise TypeError, "IP_PKTINFO ancillary data expected" unless @level == Socket::IPPROTO_IP && @type == Socket::IP_PKTINFO
      ifindex = @data.unpack1("i")
      spec = Addrinfo.new(AncillaryData.__sockaddr4(@data.byteslice(4, 4)))
      addr = Addrinfo.new(AncillaryData.__sockaddr4(@data.byteslice(8, 4)))
      [addr, ifindex, spec]
    end

    def self.ipv6_pktinfo(addr, ifindex)
      sa = addr.respond_to?(:to_sockaddr) ? addr.to_sockaddr : Addrinfo.ip(addr).to_sockaddr
      new(:INET6, :IPV6, :PKTINFO, sa.byteslice(8, 16) + [ifindex].pack("I"))
    end

    def ipv6_pktinfo
      raise TypeError, "IPV6_PKTINFO ancillary data expected" unless @level == Socket::IPPROTO_IPV6 && @type == Socket::IPV6_PKTINFO
      [Addrinfo.new(AncillaryData.__sockaddr6(@data.byteslice(0, 16))), @data.byteslice(16, 4).unpack1("I")]
    end
    def ipv6_pktinfo_addr = ipv6_pktinfo[0]
    def ipv6_pktinfo_ifindex = ipv6_pktinfo[1]

    def inspect
      fam = Socket.constants.grep(/\AAF_/).find { |c| Socket.const_get(c) == @family }&.to_s&.delete_prefix("AF_") || @family.to_s
      lvl = @level == Socket::SOL_SOCKET ? "SOCKET" : (Socket.constants.grep(/\AIPPROTO_/).find { |c| Socket.const_get(c) == @level }&.to_s&.delete_prefix("IPPROTO_") || @level.to_s)
      pre = PREFIX[@level]
      typ = pre && Socket.constants.find { |c| c.to_s.start_with?(pre) && Socket.const_get(c) == @type }&.to_s&.delete_prefix(pre) || @type.to_s
      "#<Socket::AncillaryData: #{fam} #{lvl} #{typ} #{@data.inspect}>"
    end
  end
end

class IPSocket < BasicSocket
  def addr(reverse_lookup = nil)
    __addr_array(local_address, reverse_lookup)
  end

  def peeraddr(reverse_lookup = nil)
    __addr_array(remote_address, reverse_lookup)
  end

  def __addr_array(ai, rl)
    rl = BasicSocket.__revlookup(rl, !@do_not_reverse_lookup)
    host = ai.ip_address
    host = (JDSock.getnameinfo(ai.to_sockaddr, 0)[0] rescue host) if rl
    [ai.ipv6? ? "AF_INET6" : "AF_INET", ai.ip_port, host, ai.ip_address]
  end
  private :__addr_array

  def inspect
    s = super
    return s if closed?
    a = (local_address rescue nil)
    return s unless a&.ip?
    s.sub(/>\z/, ", #{a.ipv6? ? "AF_INET6" : "AF_INET"}, #{a.ip_address}, #{a.ip_port}>")
  end

  def recvfrom(len, flags = 0)
    d, sa = JDSock.recv(fileno, len, flags, false)
    return nil if __eof?(d, len)
    [d, sa ? __addr_array(Addrinfo.new(sa), nil) : nil]
  end

  def self.getaddress(host)
    Addrinfo.getaddrinfo(host, nil, nil, :STREAM).first.ip_address
  rescue SocketError
    raise SocketError, "getaddrinfo(3): Name or service not known"
  end
end

class TCPSocket < IPSocket
  def self.gethostbyname(host)
    ai = Addrinfo.getaddrinfo(host, nil, nil, :STREAM).first
    [host, [], ai.afamily, ai.ip_address]
  end

  def initialize(host, port, local_host = nil, local_port = nil, connect_timeout: nil, resolv_timeout: nil, open_timeout: nil, fast_fallback: nil)
    __noblock_warn if block_given?
    timeout = open_timeout || connect_timeout
    last = nil
    list = Addrinfo.getaddrinfo(host, port, nil, :STREAM)
    local = local_host || local_port ? Addrinfo.getaddrinfo(local_host, local_port, nil, :STREAM) : nil
    list.each do |ai|
      fd = JDSock.socket(ai.pfamily, Socket::SOCK_STREAM, 0)
      begin
        if local
          la = local.find { |l| l.afamily == ai.afamily } or next
          JDSock.setsockopt(fd, Socket::SOL_SOCKET, Socket::SO_REUSEADDR, [1].pack("i"))
          JDSock.bind(fd, la.to_sockaddr, "bind(2) for #{la.inspect_sockaddr}")
        end
        if timeout
          r = JDSock.connect(fd, ai.to_sockaddr, true, "connect(2) for #{ai.inspect_sockaddr}")
          if r == :wait_writable
            unless JDSock.wait(fd, true, timeout)
              raise IO::TimeoutError, "Connect timed out!"
            end
            err = JDSock.getsockopt(fd, Socket::SOL_SOCKET, Socket::SO_ERROR).unpack1("i")
            JDSock.raise_errno(err, "connect(2) for #{ai.inspect_sockaddr}") if err != 0
          end
        else
          JDSock.connect(fd, ai.to_sockaddr, false, "connect(2) for #{ai.inspect_sockaddr}")
        end
        __send__(:__init_fd, fd)
        return
      rescue SystemCallError => e
        IO.for_fd(fd).close rescue nil
        last = e
      end
    end
    if last.is_a?(SystemCallError) && last.message.include?("connect(2)")
      raise last.class, "Failed to open TCP connection to #{host}:#{port} (#{last.message.sub(/\A.*? - /, "")})" if false
      raise last
    end
    raise last || SocketError.new("no address")
  end
end

class TCPServer < TCPSocket
  def initialize(host = nil, port)
    __noblock_warn if block_given?
    host = nil if host == ""
    port = 0 if port.nil?
    port = port.to_str if !port.is_a?(Integer) && !port.is_a?(String) && port.respond_to?(:to_str)
    list = Addrinfo.getaddrinfo(host, port, nil, :STREAM, nil, Socket::AI_PASSIVE)
    list = list.sort_by { |a| a.ipv4? ? 0 : 1 } if host.nil?
    last = nil
    list.each do |ai|
      fd = JDSock.socket(ai.pfamily, Socket::SOCK_STREAM, 0)
      begin
        JDSock.setsockopt(fd, Socket::SOL_SOCKET, Socket::SO_REUSEADDR, [1].pack("i"))
        JDSock.bind(fd, ai.to_sockaddr, "bind(2) for #{host.nil? ? "nil" : host.inspect} port #{port}")
        JDSock.listen(fd, Socket::SOMAXCONN)
        __send__(:__init_fd, fd)
        return
      rescue SystemCallError => e
        IO.for_fd(fd).close rescue nil
        last = e
      end
    end
    raise last
  end

  def listen(n)
    JDSock.listen(fileno, n)
    0
  end

  def accept
    fd, = JDSock.accept(fileno, false)
    TCPSocket.for_fd(fd)
  end

  def sysaccept
    JDSock.accept(fileno, false)[0]
  end

  def __accept_nonblock(exception)
    r = JDSock.accept(fileno, true)
    if r == :wait_readable
      return r unless exception
      raise IO::EAGAINWaitReadable, "Resource temporarily unavailable - accept(2) would block"
    end
    TCPSocket.for_fd(r[0])
  end
  private :__accept_nonblock
end

class UDPSocket < IPSocket
  def initialize(family = Socket::AF_INET)
    __noblock_warn if block_given?
    __send__(:__init_fd, JDSock.socket(Socket.__family(family), Socket::SOCK_DGRAM, 0))
  end

  def bind(host, port)
    host = nil if host == ""
    ai = Addrinfo.getaddrinfo(host, port, local_address.afamily, :DGRAM, nil, Socket::AI_PASSIVE).first
    JDSock.bind(fileno, ai.to_sockaddr, "bind(2) for #{host.inspect} port #{port}")
    0
  end

  def connect(host, port)
    ai = Addrinfo.getaddrinfo(host, port, local_address.afamily, :DGRAM).first
    JDSock.connect(fileno, ai.to_sockaddr, false, "connect(2) for #{host.inspect} port #{port}")
    0
  end

  def send(mesg, flags = 0, host = nil, port = nil)
    if port
      ai = Addrinfo.getaddrinfo(host, port, local_address.afamily, :DGRAM).first
      return JDSock.send(fileno, mesg.to_s, flags, ai.to_sockaddr, false)
    end
    super(mesg, flags, host)
  end

  def __recvfrom_nonblock(len, flag, str, exception)
    r = JDSock.recv(fileno, len, flag, true)
    if r == :wait_readable
      return r unless exception
      raise IO::EAGAINWaitReadable, "Resource temporarily unavailable - recvfrom(2) would block"
    end
    [__fill(str, r[0]), __addr_array(Addrinfo.new(r[1]), nil)]
  end
  private :__recvfrom_nonblock
end

class UNIXSocket < BasicSocket
  def initialize(path)
    __noblock_warn if block_given?
    fd =JDSock.socket(Socket::AF_UNIX, Socket::SOCK_STREAM, 0)
    begin
      JDSock.connect(fd, Socket.sockaddr_un(path), false, "connect(2) for #{path}")
    rescue SystemCallError
      IO.for_fd(fd).close rescue nil
      raise
    end
    @path = ""
    __send__(:__init_fd, fd)
  end

  def self.pair(type = Socket::SOCK_STREAM, protocol = 0, &blk)
    a, b = JDSock.socketpair(Socket::AF_UNIX, Socket.__socktype(type), protocol)
    BasicSocket.__pair_yield([for_fd(a), for_fd(b)], &blk)
  end
  class << self
    alias socketpair pair
  end

  def path
    @path ||= (Addrinfo.new(getsockname).unix_path rescue "")
  end

  def addr = ["AF_UNIX", path]
  def peeraddr = ["AF_UNIX", Addrinfo.new(getpeername).unix_path]

  def recvfrom(len, flags = 0, str = nil)
    d, = JDSock.recv(fileno, len, flags, false)
    return nil if __eof?(d, len)
    [__fill(str, d), ["AF_UNIX", (Addrinfo.new(getpeername).unix_path rescue "")]]
  end

  def send_io(io)
    raise NotImplementedError, "UNIXSocket#send_io is not implemented in jdruby"
  end

  def recv_io(*)
    raise NotImplementedError, "UNIXSocket#recv_io is not implemented in jdruby"
  end
end

class UNIXServer < UNIXSocket
  def initialize(path)
    __noblock_warn if block_given?
    fd = JDSock.socket(Socket::AF_UNIX, Socket::SOCK_STREAM, 0)
    begin
      JDSock.bind(fd, Socket.sockaddr_un(path), "bind(2) for #{path}")
      JDSock.listen(fd, Socket::SOMAXCONN)
    rescue SystemCallError
      IO.for_fd(fd).close rescue nil
      raise
    end
    @path = path
    __send__(:__init_fd, fd)
  end

  def listen(n)
    JDSock.listen(fileno, n)
    0
  end

  def accept
    fd, = JDSock.accept(fileno, false)
    s = UNIXSocket.for_fd(fd)
    s.instance_variable_set(:@path, @path)
    s
  end

  def sysaccept = JDSock.accept(fileno, false)[0]

  def __accept_nonblock(exception)
    r = JDSock.accept(fileno, true)
    if r == :wait_readable
      return r unless exception
      raise IO::EAGAINWaitReadable, "Resource temporarily unavailable - accept(2) would block"
    end
    UNIXSocket.for_fd(r[0])
  end
  private :__accept_nonblock
end

class Addrinfo
  def initialize(sockaddr, family = nil, socktype = nil, protocol = nil)
    arr = sockaddr.is_a?(Array)
    if arr
      fam, port, _host, ip = sockaddr
      if fam == "AF_UNIX"
        sockaddr = Socket.sockaddr_un(port)
      else
        af = Socket.__family(fam)
        node = ip || _host
        node = (af == Socket::AF_INET6 ? "::" : "0.0.0.0") if node.nil? || node == ""
        sockaddr = JDSock.getaddrinfo(node, nil, af, 0, 0, Socket::AI_NUMERICHOST)[0][3].dup
        pn = port.is_a?(Integer) || port.to_s.match?(/\A\d+\z/) ? port.to_i : Socket.getservbyname(port.to_s)
        sockaddr[2, 2] = [pn].pack("n")
      end
    end
    @sockaddr = sockaddr.to_str.b.freeze
    @afamily = @sockaddr.bytesize >= 2 ? @sockaddr.unpack1("S") : Socket::AF_UNSPEC
    @pfamily = family ? Socket.__family(family) : (arr ? @afamily : Socket::PF_UNSPEC)
    @socktype = Socket.__socktype(socktype)
    @protocol = protocol || 0
    @canonname = nil
    # CRuby (init_addrinfo -> rb_getaddrinfo with AI_NUMERICHOST|AI_NUMERICSERV): an IP
    # sockaddr with a socktype/protocol pair getaddrinfo rejects is a SocketError
    ipfam = @afamily == Socket::AF_INET || @afamily == Socket::AF_INET6
    # numeric_getaddrinfo without a socket type: only the UDP entry matches a protocol
    if ipfam && @socktype == 0 && @protocol != 0 && @protocol != Socket::IPPROTO_UDP
      raise Socket::ResolutionError, "getaddrinfo: ai_socktype not supported"
    end
    if ipfam && @socktype != 0
      # (no service: SOCK_RAW & co reject any servname with EAI_SERVICE)
      JDSock.getaddrinfo(ip_address, nil, @afamily, @socktype, @protocol, Socket::AI_NUMERICHOST)
    end
  end

  attr_reader :afamily, :pfamily, :socktype, :protocol, :canonname

  def self.__new(sa, fam, st, pr, canon = nil)
    a = new(sa, fam, st, pr)
    a.instance_variable_set(:@canonname, canon)
    a
  end

  # an Addrinfo of a socket's own address (rsock_fd_socket_addrinfo: pfamily = sa_family)
  def self.__sock(sa, st)
    new(sa, sa.bytesize >= 2 ? sa.unpack1("S") : 0, st, 0)
  end

  def self.getaddrinfo(node, service, family = nil, socktype = nil, protocol = nil, flags = nil, timeout: nil)
    Socket.__gai(node, service, Socket.__family(family), Socket.__socktype(socktype), protocol || 0, flags || 0).map do |fam, st, pr, sa, cn|
      __new(sa, fam, st, pr, cn)
    end
  end

  def self.tcp(host, port) = getaddrinfo(host, port, nil, :STREAM, Socket::IPPROTO_TCP).first
  def self.udp(host, port) = getaddrinfo(host, port, nil, :DGRAM, Socket::IPPROTO_UDP).first

  def self.ip(host)
    ai = getaddrinfo(host, nil).first
    new(ai.to_sockaddr.dup.tap { |s| s[2, 2] = "\0\0" }, ai.pfamily, 0, 0)
  end

  def self.unix(path, socktype = :STREAM) = new(Socket.sockaddr_un(path), :UNIX, socktype, 0)

  def to_sockaddr = @sockaddr
  alias to_s to_sockaddr

  def ipv4? = @afamily == Socket::AF_INET
  def ipv6? = @afamily == Socket::AF_INET6
  def ip? = ipv4? || ipv6?
  def unix? = @afamily == Socket::AF_UNIX

  def ip_port
    raise SocketError, "need IPv4 or IPv6 address" unless ip?
    @sockaddr.byteslice(2, 2).unpack1("n")
  end

  def ip_address
    raise SocketError, "need IPv4 or IPv6 address" unless ip?
    if ipv4?
      @sockaddr.byteslice(4, 4).unpack("C4").join(".")
    else
      JDSock.getnameinfo(@sockaddr, Socket::NI_NUMERICHOST | Socket::NI_NUMERICSERV)[0]
    end
  end

  def ip_unpack = [ip_address, ip_port]

  def unix_path
    raise SocketError, "need AF_UNIX address" unless unix?
    @sockaddr.byteslice(2..).split("\0", 2)[0] || ""
  end

  def ipv4_loopback? = ipv4? && @sockaddr.getbyte(4) == 127
  def ipv6_loopback? = ipv6? && @sockaddr.byteslice(8, 16) == ("\0" * 15 + "\1").b
  def ipv4_private?
    return false unless ipv4?
    a, b = @sockaddr.getbyte(4), @sockaddr.getbyte(5)
    a == 10 || (a == 172 && (b & 0xf0) == 16) || (a == 192 && b == 168)
  end
  def ipv4_multicast? = ipv4? && (@sockaddr.getbyte(4) & 0xf0) == 0xe0
  def ipv6_unspecified? = ipv6? && @sockaddr.byteslice(8, 16) == ("\0" * 16).b
  def ipv6_linklocal? = ipv6? && @sockaddr.getbyte(8) == 0xfe && (@sockaddr.getbyte(9) & 0xc0) == 0x80
  def ipv6_multicast? = ipv6? && @sockaddr.getbyte(8) == 0xff
  def ipv6_v4mapped? = ipv6? && @sockaddr.byteslice(8, 12) == ("\0" * 10 + "\xff\xff").b
  # IN6_IS_ADDR_* (netinet/in.h), compat5
  def ipv6_sitelocal? = ipv6? && @sockaddr.getbyte(8) == 0xfe && (@sockaddr.getbyte(9) & 0xc0) == 0xc0
  def ipv6_unique_local? = ipv6? && (@sockaddr.getbyte(8) & 0xfe) == 0xfc
  def ipv6_v4compat?
    ipv6? && @sockaddr.byteslice(8, 12) == ("\0" * 12).b && @sockaddr.byteslice(20, 4).unpack1("N") > 1
  end
  def ipv6_mc_nodelocal? = __mc_scope?(1)
  def ipv6_mc_linklocal? = __mc_scope?(2)
  def ipv6_mc_sitelocal? = __mc_scope?(5)
  def ipv6_mc_orglocal? = __mc_scope?(8)
  def ipv6_mc_global? = __mc_scope?(0xe)
  private def __mc_scope?(s) = ipv6_multicast? && (@sockaddr.getbyte(9) & 0x0f) == s
  def ipv6_to_ipv4
    return nil unless ipv6_v4mapped? || ipv6_v4compat?
    Addrinfo.new(["AF_INET", ip_port, nil, @sockaddr.byteslice(20, 4).unpack("C4").join(".")])
  end

  def getnameinfo(flags = 0) = JDSock.getnameinfo(@sockaddr, flags)

  def inspect_sockaddr
    if ipv4?
      ip_port == 0 ? ip_address : "#{ip_address}:#{ip_port}"
    elsif ipv6?
      ip_port == 0 ? ip_address : "[#{ip_address}]:#{ip_port}"
    elsif unix?
      p = unix_path
      p.include?("/") ? p : "UNIX #{p}"
    else
      "family:#{@afamily}"
    end
  end

  def inspect
    s = inspect_sockaddr
    proto = if ip?
              case @socktype
              when Socket::SOCK_STREAM then @protocol == 0 || @protocol == Socket::IPPROTO_TCP ? " TCP" : " SOCK_STREAM"
              when Socket::SOCK_DGRAM then @protocol == 0 || @protocol == Socket::IPPROTO_UDP ? " UDP" : " SOCK_DGRAM"
              when 0 then ""
              else " SOCK_RAW"
              end
            elsif unix?
              @socktype == Socket::SOCK_DGRAM ? " SOCK_DGRAM" : (@socktype == Socket::SOCK_STREAM ? " SOCK_STREAM" : "")
            else
              ""
            end
    s = "#{s}#{proto}"
    s += " (#{@canonname})" if @canonname
    "#<Addrinfo: #{s}>"
  end

  def ==(o) = o.is_a?(Addrinfo) && o.to_sockaddr == @sockaddr && o.socktype == @socktype
  # addrinfo_mdump / addrinfo_mload: names instead of numbers where a constant exists
  def self.__cname(prefix, v, exclude = nil)
    return v if v == 0 && prefix != "AF_" && prefix != "PF_"
    c = Socket::Constants.constants.find { |k| k.start_with?(prefix) && k != exclude && Socket::Constants.const_get(k) == v }
    c ? c.to_s : v
  end

  def self.__cval(x) = x.is_a?(String) ? Socket::Constants.const_get(x) : x

  def marshal_dump
    afam = Addrinfo.__cname("AF_", @afamily, :AF_LOCAL)
    addr = unix? ? unix_path : JDSock.getnameinfo(@sockaddr, Socket::NI_NUMERICHOST | Socket::NI_NUMERICSERV)
    pfam = Addrinfo.__cname("PF_", @pfamily, :PF_LOCAL)
    st = Addrinfo.__cname("SOCK_", @socktype)
    pr = ip? ? Addrinfo.__cname("IPPROTO_", @protocol) : @protocol
    [afam, addr, pfam, st, pr, @canonname, nil]
  end

  def marshal_load(a)
    afam, addr, pfam, st, pr, canon = a
    af = Addrinfo.__cval(afam)
    sa = if af == Socket::AF_UNIX
           Socket.sockaddr_un(addr)
         else
           JDSock.getaddrinfo(addr[0], addr[1], af, 0, 0, Socket::AI_NUMERICHOST | Socket::AI_NUMERICSERV)[0][3]
         end
    @sockaddr = sa.b.freeze
    @afamily = af
    @pfamily = Addrinfo.__cval(pfam)
    @socktype = Addrinfo.__cval(st)
    @protocol = Addrinfo.__cval(pr)
    @canonname = canon
    self
  end
end
