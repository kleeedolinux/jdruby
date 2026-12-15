# Reduction step of socket_buffered_thread.rb: where does the server thread stop?
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
Thread.new do
  s = srv.accept
  while (line = s.gets)
    $stderr.puts "L #{line.inspect}"
    n = line[1..].to_i
    args = []
    n.times do
      h = s.gets; $stderr.puts "h #{h.inspect}"
      v = s.read(h[1..].to_i); $stderr.puts "v #{v.inspect}"
      s.read(2)
      args << v
    end
    s.write("+#{args.join(' ')}\r\n")
    $stderr.puts "wrote"
  end
end
c = TCPSocket.new("127.0.0.1", port)
c.write("*2\r\n$3\r\nGET\r\n$1\r\nk\r\n*1\r\n$4\r\nINCR\r\n")
p c.gets
p c.gets
