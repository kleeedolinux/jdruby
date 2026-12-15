# redis-client `pipelined` timeout (std7): two RESP commands written in one packet; the stub
# server thread reads them with gets/read. The second command is already in the IO's read
# buffer, so gets/read must not wait for the fd to become readable again.
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
Thread.new do
  s = srv.accept
  while (line = s.gets)
    n = line[1..].to_i
    args = Array.new(n) { len = s.gets[1..].to_i; v = s.read(len); s.read(2); v }
    s.write("+#{args.join(' ')}\r\n")
  end
end
c = TCPSocket.new("127.0.0.1", port)
c.write("*2\r\n$3\r\nGET\r\n$1\r\nk\r\n*2\r\n$4\r\nINCR\r\n$1\r\nn\r\n")
require "io/wait"
2.times { p(c.wait_readable(2) ? c.gets : :timeout) }
