# A lock passed to ConditionVariable#wait may supply its own sleep operation.
cv = ConditionVariable.new
lock = Object.new
def lock.sleep(timeout) = [:slept, timeout]
p [cv.wait(lock, 12), cv.wait(lock)]
[cv, Queue.new, SizedQueue.new(1)].each do |obj|
  obj.marshal_dump
rescue TypeError => e
  p e.message
end
m = Mutex.new
m.synchronize { p [m.sleep(0), cv.wait(m, 0), m.owned?] }
p Thread.new { m.try_lock }.value, m.locked?

class CopyMutex < Mutex
  def initialize_copy(other)
    # The new wrapper is already unlocked on entry, even without super.
    @before_copy = locked?
  end
  attr_reader :before_copy
end
lock = CopyMutex.new
lock.synchronize { p [lock.dup.before_copy, lock.clone.before_copy, lock.owned?] }

[Queue, SizedQueue].each do |klass|
  q = klass.allocate
  p [klass, q.closed?, q.num_waiting, q.is_a?(SizedQueue) && q.max]
  [:size, :empty?, :clear, :push, :pop].each do |name|
    args = { push: [1], pop: [true] }.fetch(name, [])
    q.public_send(name, *args)
  rescue TypeError => e
    p [name, e.message.end_with?(" not initialized")]
  end
  args = klass == Queue ? [] : [1]
  p q.send(:initialize, *args).equal?(q)
  q.push(1)
  q.send(:initialize, *args)
  p q.size
end

# Duplicating synchronization objects must not duplicate live waiters or
# an active stack. A fresh Mutex and ThreadGroup start with empty state.
[:dup, :clone].each do |copy|
  m.synchronize { p [m.public_send(copy).locked?, m.owned?] }
  p ThreadGroup.new.enclose.public_send(copy).enclosed?
  [Thread.current, cv, Queue.new, SizedQueue.new(2), Fiber.current, Fiber.new {}].each do |obj|
    duplicate = obj.public_send(copy)
    duplicate.alive? if obj.is_a?(Fiber)
  rescue StandardError => e
    p [obj.class, e.class]
  end
end

# A kill racing with the signal must wait until the waiter has its mutex back.
ready = Queue.new
owned = nil
worker = Thread.new do
  m.synchronize do
    ready << true
    begin
      cv.wait(m)
    ensure
      owned = m.owned?
    end
  end
end
ready.pop
m.synchronize do
  cv.signal
  Thread.pass
  worker.kill
end
worker.join
p [owned, m.locked?]

q = Queue.new
q.push(message: 1)
p q.pop
class SyncScheduler
  attr_reader :events
  def initialize = @events = []
  def block(blocker, timeout)
    @events << [:blocked, blocker.class, timeout]
    Fiber.yield
  end
  def unblock(blocker, fiber)
    @events << [:unblocked, blocker.class, fiber.alive?]
  end
  def kernel_sleep(duration = nil) = Fiber.yield
  def io_wait(*) = Fiber.yield
  def fiber_interrupt(*) = nil
end

scheduler = SyncScheduler.new
Fiber.set_scheduler(scheduler)
begin
  q = SizedQueue.new(1)
  q << 1
  writer = Fiber.new { q << 2 }
  writer.resume
  p [q.num_waiting, q.pop]
  writer.resume
  p [q.num_waiting, q.pop]
  reader = Fiber.new { q.pop }
  reader.resume
  q.close
  p [reader.resume, q.num_waiting]
  p scheduler.events
ensure
  Fiber.set_scheduler(nil)
end
