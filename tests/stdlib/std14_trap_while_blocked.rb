# Signal.trap handlers run while the main thread is blocked (sleep, IO.select, Queue#pop,
# Thread#join, read on a pipe), as puma's INT/TERM traps in `rails server`.
def check(name)
  got = []
  old = Signal.trap("TERM") { got << :term }
  r, w = IO.pipe
  killer = Thread.new { sleep 0.2; Process.kill("TERM", Process.pid); sleep 0.2; w.write("x") }
  yield r
  killer.join
  Signal.trap("TERM", old)
  p [name, got]
ensure
  r&.close
  w&.close
end
check(:sleep) { sleep 0.6 }
check(:select) { |r| IO.select([r], nil, nil, 2) }
check(:read) { |r| r.read(1) }
check(:queue) { q = Queue.new; t = Thread.new { sleep 0.6; q << 1 }; q.pop; t.join }
check(:join) { Thread.new { sleep 0.6 }.join }
# a trap that raises interrupts the blocking call (puma: trap("INT") { raise Interrupt } style)
begin
  Signal.trap("INT") { raise Interrupt }
  Thread.new { sleep 0.2; Process.kill("INT", Process.pid) }
  sleep 3
  p :not_interrupted
rescue Interrupt
  p :interrupted
end
# default INT without a trap raises Interrupt in the main thread
Signal.trap("INT", "DEFAULT")
begin
  Thread.new { sleep 0.2; Process.kill("INT", Process.pid) }
  sleep 3
rescue Interrupt => e
  p [:default_int, e.class]
end
