# Thread status inside a kill's ensure, Thread#wakeup ending a timed sleep and a
# ConditionVariable wait, File#flock waiting in a thread, recursive Set#flatten
# (ruby/spec core/thread/{alive,status,stop,to_s}, conditionvariable/wait, file/flock,
# set/flatten: all timed out).
t = Thread.new do
  Thread.current.report_on_exception = false
  begin
    Thread.current.kill
  ensure
    Thread.stop
  end
end
Thread.pass while t.status and t.status != "sleep"
p t.status, t.alive?
t.wakeup
t.join
p t.status

t = Thread.new { sleep 30; :woke }
Thread.pass until t.status == "sleep"
t.wakeup
p t.value

m = Mutex.new
cv = ConditionVariable.new
t = Thread.new { m.synchronize { cv.wait(m) }; :cv_woke }
Thread.pass until t.status == "sleep"
t.run
p t.value

require "tempfile"
f = Tempfile.new("c2lock")
a = File.open(f.path)
b = File.open(f.path)
a.flock(File::LOCK_EX)
p b.flock(File::LOCK_EX | File::LOCK_NB)
locked = false
t = Thread.new { b.flock(File::LOCK_EX); locked = true }
Thread.pass until t.status == "sleep"
p locked
a.flock(File::LOCK_UN)
t.join
p locked

s = Set[1]
s << s
begin
  s.flatten
rescue ArgumentError => e
  p e.message
end
p Set[1, Set[2, Set[3]]].flatten
s = Set[1, Set[2]]
p s.flatten!, s.flatten!
p Set[1].compare_by_identity.flatten.compare_by_identity?
spawner = Thread.new { Array.new(20) { Thread.new {} } }
n = 0
n += 1 while spawner.alive?
p spawner.value.each(&:join).size
# a Fiber blocking inside a thread: the thread sleeps and Thread#kill reaches the fiber
rec = nil
t = Thread.new do
  Fiber.new { sleep }.resume
  rec = :fiber_resumed
end
Thread.pass while t.status and t.status != "sleep"
p t.status
t.kill
t.join
p rec, t.status
q = Queue.new
t = Thread.new { Fiber.new { q.pop }.resume }
Thread.pass until t.status == "sleep"
q << 5
p t.value
# Fiber#kill runs ensure and ends the fiber; Thread#kill through a fiber still ends the thread
log = []
f = Fiber.new { begin; Fiber.yield 1; log << :after; ensure; log << :ensure; end }
p f.resume, f.kill.equal?(f), f.alive?, log
p Fiber.new { log << :never }.kill.alive?, log
g = Fiber.new { Fiber.current.kill; log << :no }
p g.resume, g.alive?, log
