# Enumerator#next runs the block in its own Fiber: Fiber.current differs, fiber-locals and
# fiber attributes are not shared (ActiveSupport IsolatedExecutionState :fiber)
class Fiber
  attr_accessor :state_x
end
Fiber.current.state_x = 42
Thread.current[:fl] = 1
Fiber[:st] = 5
outer = Fiber.current
e = Enumerator.new do |y|
  y << Fiber.current.equal?(outer)
  y << Fiber.current.state_x
  y << Thread.current[:fl]
  y << Fiber[:st]
end
p e.next, e.next, e.next, e.next
p Fiber.current.state_x, Thread.current[:fl]
# a new Thread runs in its own root fiber
p Thread.new { [Fiber.current.equal?(outer), Fiber.current.state_x, Fiber.current.equal?(Fiber.current)] }.value
p Fiber.current.equal?(outer)
