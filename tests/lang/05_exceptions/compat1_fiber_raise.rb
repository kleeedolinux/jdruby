# Fiber#raise: delivered at the fiber's Fiber.yield; unborn/dead/current fibers
f = Fiber.new do
  begin
    Fiber.yield :first
  rescue => e
    [:rescued, e.class, e.message]
  end
end
p f.resume
p f.raise(ArgumentError, "boom")
p f.alive?

g = Fiber.new { Fiber.yield; :never }
g.resume
begin
  g.raise "plain"
rescue => e
  p [e.class, e.message]
end
p g.alive?

begin
  Fiber.new { 1 }.raise
rescue FiberError => e
  p e.message
end

h = Fiber.new { 1 }
h.resume
begin
  h.raise
rescue FiberError => e
  p e.class
end

begin
  Fiber.current.raise IndexError, "self"
rescue IndexError => e
  p e.message
end

k = Fiber.new { Fiber.yield }
k.resume
begin
  k.raise TypeError, "with cause", cause: nil
rescue TypeError => e
  p [e.message, e.cause]
end
p Fiber.public_instance_methods.include?(:raise)
