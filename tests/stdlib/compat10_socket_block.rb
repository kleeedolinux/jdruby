require "socket"
# compat10: a send on a full stream socket waits (thread status "sleep") instead of
# blocking the process, and is interruptible by Thread#kill
srv = TCPServer.new("127.0.0.1", 0)
c = TCPSocket.new("127.0.0.1", srv.addr[1])
s = srv.accept
t = Thread.new { 10.times { c.sendmsg("hello" * 1_000_000) } }
st = nil
500.times do
  st = t.status
  break if st == "sleep" || st == false
  Thread.pass
end
p st
t.kill
t.join
p t.status
c.close; s.close; srv.close
