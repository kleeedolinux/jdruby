require "socket"
# Thread#kill / Thread#raise interrupt a green thread blocked in a wait
srv = TCPServer.new("127.0.0.1", 0)
log = []
t = Thread.new do
  begin
    srv.accept
  ensure
    log << :ensure_ran
  end
end
Thread.pass until t.status == "sleep"
t.kill
p t.join(2).equal?(t), t.alive?, t.value, log

q = Queue.new
t2 = Thread.new do
  q.pop
rescue ArgumentError => e
  "rescued #{e.message}"
end
Thread.pass until t2.status == "sleep"
t2.raise(ArgumentError, "boom")
p t2.value

t3 = Thread.new { sleep 10 }
t3.report_on_exception = false
Thread.pass until t3.status == "sleep"
t3.raise("plain")
begin
  t3.join
rescue RuntimeError => e
  p [e.class, e.message]
end

r, w = IO.pipe
t4 = Thread.new { r.read(1) }
Thread.pass until t4.status == "sleep"
t4.kill
p t4.join(2).equal?(t4)
t5 = Thread.new { begin; sleep; rescue Exception; :caught; end }
Thread.pass until t5.status == "sleep"
t5.kill
p t5.value
srv.close
