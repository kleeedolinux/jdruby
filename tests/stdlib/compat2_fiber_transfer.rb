# Fiber#transfer (ruby/spec core/fiber/transfer; task 2: Fiber#transfer was missing).
log = []
f2 = nil
f1 = Fiber.new do |x|
  log << [:f1, x]
  y = f2.transfer(:to_f2)
  log << [:f1_back, y]
  :f1_done
end
f2 = Fiber.new do |x|
  log << [:f2, x]
  f1.transfer(:to_f1)
  log << :never
end
p f1.transfer(:start), log
begin
  f2.resume
rescue FiberError => e
  p e.message
end
main = Fiber.current
g = Fiber.new { |v| main.transfer(v * 2); :g_done }
p g.transfer(21), g.alive?, g.transfer, g.alive?
h = Fiber.new { Fiber.yield }
begin
  Fiber.new { h.transfer }.transfer
rescue FiberError => e
  p e.class
end
t = Fiber.new { Fiber.yield 1 }
p t.resume
begin
  t.transfer
rescue FiberError => e
  p e.message
end
y = Fiber.new { Fiber.yield }
begin
  y.transfer
rescue FiberError => e
  p e.message
end
