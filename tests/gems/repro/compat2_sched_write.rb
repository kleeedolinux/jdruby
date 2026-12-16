# compat2: IO#write of a full nonblocking pipe from a scheduled fiber must go through
# scheduler.io_wait (ruby/spec core/io/write "with Fiber scheduler").
require "io/nonblock"
class S
  attr_reader :events
  def initialize = @events = []
  def block(*a) = (@events << [:block]; Fiber.yield)
  def unblock(*a) = nil
  def kernel_sleep(*a) = Fiber.yield
  def io_wait(*a) = (@events << [:io_wait, a[1], a[2]]; Fiber.yield)
  def fiber(*a, &b) = Fiber.new(blocking: false, &b).tap(&:resume)
  def fiber_interrupt(*a) = nil
end
r, w = IO.pipe
w.nonblock = true
nil until w.write_nonblock("x" * 65536, exception: false) == :wait_writable
Fiber.set_scheduler(S.new)
$stderr.puts "scheduling"
writer = Fiber.schedule { w.write("y") }
$stderr.puts "events #{Fiber.scheduler.events.inspect}"
nil until r.read_nonblock(65536, exception: false) == :wait_readable
writer.resume(IO::WRITABLE) while writer.alive?
$stderr.puts "done"
Fiber.set_scheduler(nil)
