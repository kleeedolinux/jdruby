# Fiber scheduler interface: Fiber.set_scheduler/scheduler/current_scheduler/schedule,
# Fiber.new(blocking:), Fiber.blocking, Kernel#sleep -> #kernel_sleep, Queue#pop ->
# #block / Queue#push -> #unblock, close at exit before earlier at_exit handlers
# (ruby/spec core/fiber/*scheduler*, kernel/sleep, queue/pop; async/falcon need it).
class LogSched
  attr_reader :events
  def initialize = @events = []
  def block(*a) = (@events << [:block, a.size]; Fiber.yield)
  def unblock(*a) = (@events << [:unblock, a.size]; nil)
  def kernel_sleep(*a) = (@events << [:kernel_sleep, a]; Fiber.yield)
  def io_wait(*a) = (@events << [:io_wait]; Fiber.yield)
  def fiber(*a, &b) = (@events << [:fiber]; Fiber.new(blocking: false, &b).tap(&:resume))
  def close = print("closed\n")
end
p Fiber.scheduler, Fiber.current_scheduler, Fiber.blocking?, Fiber.new {}.blocking?, Fiber.new(blocking: true) {}.blocking?
begin
  Fiber.schedule {}
rescue RuntimeError => e
  p e.message
end
begin
  Fiber.set_scheduler(Object.new)
rescue ArgumentError => e
  p e.message
end
s = LogSched.new
p Fiber.set_scheduler(s).equal?(s), Fiber.scheduler.equal?(s), Fiber.current_scheduler
seen = []
Fiber.new(blocking: false) { seen << Fiber.current_scheduler.equal?(s); Fiber.blocking { seen << Fiber.current_scheduler } ; seen << Fiber.blocking? }.resume
Fiber.new(blocking: true) { seen << Fiber.current_scheduler }.resume
p seen
f = Fiber.new(blocking: false) { sleep(0.5); :slept }
f.resume
p s.events.last, f.resume
q = Queue.new
r = nil
popper = Fiber.schedule { r = q.pop }
p s.events.last, q.num_waiting
Fiber.schedule { q << 42 }
p s.events.last
popper.resume while popper.alive?
p r
at_exit { print "at_exit\n" }
