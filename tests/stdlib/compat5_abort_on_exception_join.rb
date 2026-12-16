# abort_on_exception + join: the joiner sees the thread's exception once, not again at
# its next blocking call (activerecord test helper sets Thread.abort_on_exception = true)
Thread.abort_on_exception = true
Thread.report_on_exception = false
begin
  Thread.new { raise ThreadError, "first" }.join
rescue ThreadError => e
  p [:join, e.message]
end
begin
  t = Thread.new { 42 }
  p t.join.value
  q = Queue.new
  Thread.new { q << :ok }
  p q.pop
  sleep 0.01
  p :clean
rescue => e
  p [:leaked, e.class, e.message]
end
begin
  Thread.new { sleep 0.02; raise IOError, "second" }
  sleep 0.5
  p :not_reached
rescue IOError => e
  p [:async, e.message]
end
begin
  sleep 0.01
  p :clean2
rescue => e
  p [:leaked2, e.message]
end
