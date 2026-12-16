# Thread#kill of a thread spinning on Thread.pass must stop it; status while
# spinning is "run" (ruby/spec core/thread/* status_of_running_thread)
st = nil
t = Thread.new do
  st = :running
  loop { Thread.pass }
end
Thread.pass while t.status and t.status != "run"
p t.status
t.kill
t.join
p t.status
p t.alive?
