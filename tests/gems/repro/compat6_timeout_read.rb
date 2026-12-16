require "socket"
require "timeout"
$stdout.sync = true
server = TCPServer.new("127.0.0.1", 0)
c = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
peer = server.accept
by = ENV["BY"] ? Thread.new { loop { sleep 0.05 } } : nil
p :start
begin
  Timeout.timeout(0.3) do
    p [:in, Thread.current == Thread.main]
    case ENV["M"]
    when "pipe" then IO.pipe[0].read(1)
    when "sleep" then sleep 3
    when "busy" then t = Time.now; nil while Time.now - t < 2
    else c.read(5)
    end
  end
rescue Timeout::Error => e
  p e.class
end
p :done
