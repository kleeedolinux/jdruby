# An exception re-raised by Thread#join must not surface again later in the joining thread
# (activerecord connection_pool_test: ThreadError appeared in a later test)
Thread.report_on_exception = false
require 'monitor'
mon = Monitor.new
cond = mon.new_cond
q = Queue.new
begin
  Thread.new { mon.synchronize { }; raise ThreadError }.join
rescue ThreadError => e
  p [:joined, e.class]
end
5.times do |i|
  begin
    t = Thread.new { mon.synchronize { cond.signal }; q << i }
    mon.synchronize { cond.wait(0.05) }
    q.pop
    t.join
    sleep 0.01
    Thread.pass
  rescue => e
    p [:leaked, i, e.class]
  end
end
begin
  th = Thread.new { sleep 0.05; raise ThreadError, "x" }
  th.join
rescue ThreadError => e
  p [:joined2, e.message]
end
m = Mutex.new
cv = ConditionVariable.new
begin
  10.times do
    m.synchronize { cv.wait(m, 0.01) }
    Queue.new.tap { |qq| Thread.new { qq << 1 }; qq.pop }
  end
  p :clean
rescue => e
  p [:leaked2, e.class]
end
begin
  th.join
rescue ThreadError => e
  p [:rejoin, e.message]
end
p th.status
# the dead thread is garbage: a later thread (same slot?) must not inherit its exception
def raiser
  Thread.new { raise ThreadError, "old" }.join
rescue ThreadError
  :ok
end
leaks = 0
50.times do |i|
  raiser
  GC.start if i % 10 == 0
  begin
    Thread.new { i }.join
    Thread.new { Thread.current[:x] = 1 }.value
  rescue ThreadError
    leaks += 1
  end
end
p leaks
