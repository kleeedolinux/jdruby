# Timeout.timeout around a blocking socket read must interrupt the reading thread, not a
# bystander thread that is sleeping (puma test_puma_server: ExitException in the trim thread).
require "socket"
require "timeout"

server = TCPServer.new("127.0.0.1", 0)
c = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
peer = server.accept
by = Thread.new do
  n = 0
  loop { sleep 0.05; n += 1 }
rescue Exception => e
  p [:bystander_got, e.class]
end
[:read, :readpartial, :gets, :sysread, :wait_readable].each do |m|
  t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  begin
    Timeout.timeout(0.3) do
      case m
      when :read then c.read(5)
      when :readpartial then c.readpartial(5)
      when :gets then c.gets
      when :sysread then c.sysread(5)
      when :wait_readable then require("io/wait"); c.wait_readable
      end
    end
    p [m, :no_timeout]
  rescue Timeout::Error => e
    p [m, e.class, (Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0) < 2]
  end
end
p by.alive?
r, w = IO.pipe
t = Thread.new do
  Timeout.timeout(0.3) { r.read(1) }
rescue Timeout::Error
  :timed_out
end
p t.value
p by.alive?
by.kill
peer.close
