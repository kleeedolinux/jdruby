# Socket#shutdown from another thread wakes a reader blocked on the same socket and the
# peer sees EOF (tests/gems/rails_suite/fake_redis.rb CLIENT KILL)
require "socket"
srv = TCPServer.new("127.0.0.1", 0)
cli = TCPSocket.new("127.0.0.1", srv.addr[1])
s = srv.accept
reader = Thread.new { s.gets }
sleep 0.2
s.shutdown(Socket::SHUT_RDWR)
p reader.join(5)&.value
p cli.read(10)
t = Thread.new { cli.gets }
sleep 0.1
p t.join(2)&.value
