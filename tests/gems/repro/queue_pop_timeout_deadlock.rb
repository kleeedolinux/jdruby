# False "No live threads left. Deadlock?" (std7; seen with the timeout gem 0.6.1 and listen):
# Queue#pop in the main thread while another thread sleeps in a timed
# ConditionVariable#wait must not be reported as a deadlock; the timed waiter wakes up and
# raises into main. Shape of timeout-0.6.1 create_timeout_thread / add_request.
q = Queue.new
m = Mutex.new
cv = ConditionVariable.new
main = Thread.current
Thread.new do
  req = q.pop # blocked here (no deadline) when main pushes
  m.synchronize { cv.wait(m, 0.3) if req }
  main.raise(RuntimeError, "woke")
end
sleep 0.05
m.synchronize { q << :req; cv.signal }
begin
  Queue.new.pop
rescue RuntimeError => e
  puts "ok #{e.message}"
end
