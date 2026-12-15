# puma's server thread: IO.select([listener, pipe], nil, nil, timeout) in a green thread
# must wake when a client connects from another thread; optionally with a NIO::Selector
# blocked in select in a third thread (ARGV[0] == "nio"). Reference: [:accepted, "hi"].
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
port = srv.addr[1]
rd, wr = IO.pipe
if ARGV[0] == "nio"
  require "nio"
  sel = NIO::Selector.new
  Thread.new { sel.select(30) }
end
t = Thread.new do
  ios = IO.select([srv, rd], nil, nil, 20)
  c = ios && ios[0].include?(srv) ? srv.accept_nonblock : nil
  [:accepted, c&.gets&.chomp]
end
sleep 0.2
s = TCPSocket.new("127.0.0.1", port)
s.puts "hi"
p t.value
