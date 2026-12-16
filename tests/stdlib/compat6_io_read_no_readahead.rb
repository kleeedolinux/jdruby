# IO#read(n), readpartial and read_nonblock must not read ahead of what they return:
# the rest stays in the kernel, where a second IO on the same fd (or nio4r's epoll) sees it.
require "socket"

r, w = IO.pipe
raw = IO.for_fd(r.fileno, autoclose: false)
w.write("Xdata")
w.flush
p r.read(1)
p raw.read_nonblock(1, exception: false)
p r.readpartial(1)
p raw.read_nonblock(1, exception: false)
p r.read_nonblock(1)
p raw.read_nonblock(1, exception: false)
w.close
p r.read(3)
p r.read

server = TCPServer.new("127.0.0.1", 0)
sock = TCPSocket.new("127.0.0.1", server.local_address.ip_port)
peer = server.accept
rawsock = IO.for_fd(sock.fileno, autoclose: false)
peer << "Xdata"
peer.flush
sleep 0.05
p sock.read(1)
p rawsock.read_nonblock(2, exception: false)
p sock.read(2)
peer.close
p sock.read(10)
[sock, server].each(&:close)

File.write("/tmp/compat6_io_read_#{$$}", "a" * 100_000 + "b")
File.open("/tmp/compat6_io_read_#{$$}") do |f|
  p f.read(99_999).size
  p f.read(5)
  p f.gets
end
File.delete("/tmp/compat6_io_read_#{$$}")
