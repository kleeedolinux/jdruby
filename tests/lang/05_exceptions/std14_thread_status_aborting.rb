# Thread#status is "aborting" while ensure blocks run during Thread#kill
q = Queue.new
seen = []
t = Thread.new do
  begin
    q.push 1
    sleep
  ensure
    seen << Thread.current.status
    seen << Thread.current.alive?
  end
end
q.pop
t.kill
t.join
p seen
p t.status

# completed normally: ensure sees "run"
t2 = Thread.new { begin; 1; ensure; seen << Thread.current.status; end }
t2.join
p seen.last
