require "socket"
$stdout.sync = true
server = TCPServer.new("127.0.0.1", 0)
c = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
peer = server.accept
main = Thread.current
by = ENV["BY"] ? Thread.new { loop { sleep 0.05 } } : nil
q = Queue.new
t = Thread.new { sleep 0.3; p [:target, main.inspect[0, 20], Thread.main == main]; main.raise(RuntimeError, "boom") }
begin
  case ENV["M"]
  when "sleep" then sleep 3
  when "pipe" then IO.pipe[0].read(1)
  when "q" then q.pop
  else c.read(5)
  end
rescue => e
  p [e.class, e.message]
end
p :done
