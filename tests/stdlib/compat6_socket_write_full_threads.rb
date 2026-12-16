# A thread whose socket write blocks (peer not reading, send buffer full) must not stop
# the other threads (puma streamed-chunked-body shutdown test).
require "socket"
require "timeout"
server = TCPServer.new("127.0.0.1", 0)
c = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
peer = server.accept
written = 0
w = Thread.new do
  chunk = "a" * 65536
  loop { c.write(chunk); written += chunk.size }
rescue IOError, SystemCallError => e
  :stopped
end
ticks = 0
t = Thread.new { 10.times { sleep 0.02; ticks += 1 } }
t.join
p ticks
p written > 0
got = 0
Timeout.timeout(10) { got += peer.readpartial(1 << 20).size while got < 1_000_000 }
p got >= 1_000_000
c.close
p w.join(5) ? w.value : :hung
peer.close
