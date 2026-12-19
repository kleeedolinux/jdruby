# Local sockets only. A transferred descriptor shares its file position with
# the sender but has independent ownership and a distinct descriptor number.
require "socket"
require "io/nonblock"

def outcome
  yield
rescue StandardError => error
  error.class
end

UNIXSocket.pair do |a, b|
  p [outcome { b.recv_nonblock(-1, exception: false) }, outcome { a.send_io((1 << 32) + a.fileno) }]
end

UNIXSocket.pair do |a, b|
  p [a.nonblock?, b.nonblock?, b.recv_nonblock(1, exception: false)]
  b.timeout = 0
  p outcome { b.recv(1) }
  b.timeout = nil
  File.open(__FILE__, "rb") do |file|
    p a.send_io(file)
    copy = b.recv_io(File, File::RDONLY)
    p [copy.class, copy.fileno != file.fileno, copy.read(2), file.pos]
    copy.close
    p a.send_io(file.fileno)
    fd = b.recv_io(nil)
    p [fd.class, fd != file.fileno]
    IO.for_fd(fd).close
  end
  IO.pipe do |r, w|
    a.send_io(w)
    copy = b.recv_io
    w.close
    copy.write("abc")
    copy.close
    p [copy.class, r.read]
  end
  a.write("ok")
  p b.recvfrom(2)
end

class SocketProbeScheduler
  def block(*) = nil
  def unblock(*) = nil
  def kernel_sleep(*) = nil
  def fiber_interrupt(*) = nil
  def io_wait(io, events, timeout)
    Fiber.yield [io, events, timeout]
  end
end

TCPServer.open("127.0.0.1", 0) do |server|
  p [server.nonblock?, server.accept_nonblock(exception: false)]
  server.timeout = 0
  p outcome { server.accept }
  server.timeout = nil
  Fiber.set_scheduler(SocketProbeScheduler.new)
  begin
    f = Fiber.new(blocking: false) { server.accept }
    obj, mask, timeout = f.resume
    p [obj.equal?(server), mask == IO::READABLE, timeout]
    p outcome { f.resume(false) }
  ensure
    Fiber.set_scheduler(nil)
  end
  TCPSocket.open("127.0.0.1", server.addr[1]) do |client|
    peer = server.accept
    begin
      p [peer.class, peer.nonblock?, client.nonblock?, peer.close_on_exec?]
      client.write("ping")
      client.close_write
      p peer.read
    ensure
      peer.close
    end
  end
end
Socket.open(:INET, :DGRAM) do |socket|
  p [socket.nonblock?, outcome { socket.connect_nonblock(123) }]
end
