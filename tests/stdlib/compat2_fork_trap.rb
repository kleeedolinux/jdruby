# A Signal.trap handler installed in a forked child runs there (the dispatcher must
# survive fork; ruby/spec core/process/wait "doesn't block ... WNOHANG").
Signal.trap("USR1") { }
# TERM may arrive before the readiness write has released its IO lock.
# Avoid reentering the same stream from the signal handler.
ready_r, ready_w = IO.pipe
r, w = IO.pipe
pid = fork do
  ready_r.close
  r.close
  Signal.trap("TERM") { w << "term\n"; w.close; exit!(0) }
  ready_w << "ready\n"
  sleep
end
ready_w.close
w.close
p ready_r.gets
ready_r.close
Process.kill("TERM", pid)
p r.gets
r.close
Process.wait(pid)
p $?.success?
# handlers run on the main thread; an exception from one is raised there
seen = nil
Signal.trap("USR2") { seen = Thread.current.equal?(Thread.main) }
Process.kill("USR2", Process.pid)
sleep 0.2
p seen
Signal.trap("USR2") { raise IOError, "from handler" }
begin
  Process.kill("USR2", Process.pid)
  sleep 1
rescue IOError => e
  p e.message
end
# trap return values and argument checks (signal.c trap_signm / trap_handler)
p trap(:HUP, "DEFAULT"), trap(:PIPE, "DEFAULT"), trap(:TTIN, "DEFAULT"), trap(:WINCH, nil), trap(:WINCH, :SIG_IGN), trap(:WINCH, ""), trap(:WINCH, "SYSTEM_DEFAULT"), trap(:WINCH, "DEFAULT")
[300, "-HUP", nil, :SEGV, :KILL].each do |s|
  trap(s) {}
rescue ArgumentError, SystemCallError => e
  p [e.class, e.message]
end
class CallMe
  def call(n) = $called = n
end
trap(:USR1, CallMe.new)
Process.kill(:USR1, Process.pid)
sleep 0.1
p $called
at_exit { print "at_exit 1\n" }
trap(:EXIT) { print "exit trap\n" }
at_exit { print "at_exit 2\n" }
