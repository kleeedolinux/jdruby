# Mutex ownership is per Fiber (CRuby 3.0+; concurrent-ruby LockLocalVar)
m = Mutex.new
p(m.synchronize { Fiber.new { m.owned? }.resume })
p(m.synchronize { m.owned? })
m.synchronize do
  p((Fiber.new { m.lock }.resume rescue [$!.class, $!.message]))
  p((Fiber.new { m.unlock }.resume rescue [$!.class, $!.message]))
  p((Fiber.new { m.try_lock }.resume))
end
p m.locked?
f = Fiber.new { m.lock; Fiber.yield m.owned?; m.owned? }
p f.resume, m.owned?, m.locked?
p f.resume
p((m.unlock rescue $!.message))
m2 = Mutex.new
t = Thread.new { m2.synchronize { Fiber.new { m2.owned? }.resume } }
p t.value
q = Mutex.new
p((q.synchronize { q.lock } rescue $!.message))
