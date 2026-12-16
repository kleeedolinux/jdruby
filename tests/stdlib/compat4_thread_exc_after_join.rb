# An exception that ended a thread is raised by join once; it must not resurface later in
# the joining thread (ActiveRecord connection_pool_test: ThreadError in a later CV wait,
# inside a minitest parallel worker thread).
require "monitor"
Thread.report_on_exception = false
def body
  mon = Monitor.new
  cond = mon.new_cond
  t = Thread.new do
    mon.synchronize { cond.wait(0.01) }
    raise ThreadError
  end
  begin
    t.join
  rescue ThreadError => e
    p [:joined, e.class]
  end
  r = mon.synchronize { cond.wait(0.05) }
  p [:waited, r]
  r = mon.synchronize { cond.wait_until { false } rescue $!.class } if false
  q = Queue.new
  p((Timeout.timeout(0.05) { q.pop } rescue $!.class)) if defined?(Timeout)
  m = Mutex.new
  cv = ConditionVariable.new
  m.synchronize { cv.wait(m, 0.05) }
  p((q.pop(timeout: 0.05)))
  sleep 0.02
  p :body_done
end
body
w = Thread.new { body; :worker_ok }
p((w.value rescue [:leaked, $!.class]))
w2 = Thread.new { begin; raise ThreadError; rescue ThreadError; end; Thread.pass; sleep 0.01; :w2_ok }
p((w2.join && w2.value rescue [:leaked2, $!.class]))
