# Fiber.allocate creates an uninitialized wrapper. Subclasses set their
# own state before invoking Fiber#initialize.
class WorkerFiber < Fiber
  def initialize(factor)
    @factor = factor
    super(blocking: true) { |value| [@factor * value, Fiber.current.blocking?] }
  end
end
p WorkerFiber.new(3).resume(4)
uninitialized = Fiber.allocate
begin
  uninitialized.alive?
rescue FiberError => e
  p [e.class, e.message]
end
uninitialized.send(:initialize) { :started }
p uninitialized.resume
begin
  uninitialized.send(:initialize) {}
rescue RuntimeError => e
  p [e.class, e.message]
end

# A transfer leaves the resume chain intact even when a detached fiber resumes a child.
events = []
outer = Fiber.new do
  middle = Fiber.new do
    Fiber.new do
      Fiber.new { GC.start; :leaf }.transfer
      events << :inner
    end.resume
    events << :middle
  end
  events << middle.transfer
  Fiber.yield :paused
  :done
end
p [outer.resume, outer.resume, events]

root = Fiber.current
f = Fiber.new do
  begin
    root.transfer(:ready)
  rescue ArgumentError => e
    [e.message, e.cause&.message]
  end
end
p f.transfer
begin
  raise "caller"
rescue
  p f.raise(ArgumentError, "sent")
end

events.clear
other = Fiber.new { events << :transferred }
f = Fiber.new do
  Fiber.yield
ensure
  events << :ensure
  other.transfer
end
f.resume
p [f.kill.equal?(f), f.kill, f.alive?, other.alive?, events]

p Fiber.new { Fiber.new { Fiber.current.kill }.transfer; :back }.resume
p Fiber.new { |n:| n + 2 }.transfer(n: 3)
p Fiber.new { |n:| n * 2 }.resume(n: 3)
t = Thread.new { Fiber.new { Fiber.current }.resume }
p t.value.alive?
[:resume, :transfer, :raise, :kill].each do |method|
  f = Fiber.new { Fiber.yield }
  f.resume if [:raise, :kill].include?(method)
  p Thread.new {
    begin
      f.public_send(method)
    rescue FiberError => e
      [method, e.message]
    end
  }.value
end

state = {token: 1}
f = Fiber.new(storage: state) do
  Fiber.current.storage[:token] = 3
  Fiber[:extra] = true
  Fiber.current.storage
end
state[:token] = 2
p [f.resume, state, Fiber.new(storage: nil) { Fiber.current.storage }.resume]

# The scheduler parks a green thread if a transferred fiber blocks in Queue#pop.
q = Queue.new
worker = Thread.new do
  owner = Thread.current
  Fiber.new do
    Fiber.new { [q.pop, Thread.current.equal?(owner)] }.transfer
  end.resume
end
Thread.pass until worker.stop?
GC.start
q << :message
p worker.value

f = Fiber.new { Fiber.yield }
p [f.backtrace, f.backtrace_locations]
f.resume
p [f.backtrace(0, 1).size, f.backtrace_locations(0..0).first.class,
   f.backtrace_locations.map(&:to_s) == f.backtrace]
f.resume
p [f.backtrace, f.backtrace_locations]

worker = Thread.new do
  Thread.current[:scope] = :root
  inner = Fiber.new do
    Thread.current[:scope] = :inner
    q.pop
    Thread.current[:scope]
  end
  [inner.resume, Thread.current[:scope]]
end
Thread.pass until worker.stop?
p [worker[:scope], worker.backtrace.first.include?("pop")]
worker[:scope] = :updated
q << :go
p worker.value
