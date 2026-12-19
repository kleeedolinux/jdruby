# Socket reads (recv/recvfrom/read/gets/accept) in one green thread must not block the
# others (ruby/spec library/net-ftp: the dummy server thread recv()s on the data socket
# while the client thread has not written yet: 14 files timed out).
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
got = []
ready = Queue.new
t = Thread.new do
  s = srv.accept
  # TCP can split or coalesce writes. Have the writer wait for each new
  # read operation so a delayed thread cannot consume the next message.
  [[:recv, 3], [:recvfrom, 3], [:readpartial, 5]].each do |op, n|
    ready << op
    buf = +""
    while buf.bytesize < n
      chunk = s.public_send(op, n - buf.bytesize)
      chunk = chunk[0] if op == :recvfrom
      raise "unexpected EOF" if chunk.empty?
      buf << chunk
    end
    got << buf
  end
  s.close
end
c = TCPSocket.new("127.0.0.1", port)
%w[one two three].each do |message|
  ready.pop
  sleep 0.01 # give the reader a chance to wait on the socket
  c.write message
end
raise "socket thread did not finish" unless t.join(5)
c.close
srv.close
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
