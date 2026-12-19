# Descriptor state, buffered IO, timeouts and fiber scheduler arguments.
require "io/nonblock"
def wait_api
  %i[wait wait_priority wait_readable wait_writable nread ready?].select { |method| IO.method_defined?(method) }
end
before_wait = wait_api
require "io/wait"
p [:wait_api, before_wait, wait_api]

def outcome
  yield
rescue StandardError => error
  error.class
end

class ProbePipe < IO
  attr_reader :initialized

  def initialize(...)
    super
    @initialized = true
  end
end

ProbePipe.pipe do |r, w|
  p [r.initialized, w.initialized, r.nonblock?, w.nonblock?, w.sync]
  p [r.wait_readable(0), w.wait_writable(0) == w]
  p [r.wait(IO::READABLE, 0), w.wait(IO::WRITABLE, 0)]
  p [outcome { r.wait(0, 0) }, outcome { r.wait(0, 1, :r) }]
  p [outcome { r.read_nonblock(1, exception: nil) },
     outcome { w.write_nonblock("x", exception: 0) }]
  p r.read_nonblock(1, exception: false)
  r.timeout = 0
  p [r.timeout, r.wait_readable, outcome { r.read(1) }]
  r.timeout = nil
  w.write("abc")
  data = +""
  r.ioctl(0x541b, data) # FIONREAD on Linux
  p [data.bytesize, data.unpack1("I"), r.readpartial(1)]
  p [r.getbyte, r.wait_readable(0) == true, r.wait(IO::READABLE, 0)]
  r.ungetbyte((1 << 80) + 255)
  p [r.read(2).bytes, outcome { r.ungetc(nil) }]
  r.set_encoding("IBM437")
  r.ungetc(130)
  p r.getc.bytes
  w.close_write
  p [w.close_write, outcome { w.dup }, r.read(1), r.close_read, r.close_read]
end

IO.pipe do |r, w|
  writer = Thread.new { w.write("hello") }
  p r.read(5)
  writer.join
  w.set_encoding("UTF-8:ISO-8859-1")
  w.binmode
  copy = w.dup
  p [copy.binmode?, copy.sync, copy.external_encoding.name, copy.internal_encoding]
  copy.close
  p w.set_encoding_by_bom
end

File.open(__FILE__, "rb") do |f|
  f.getbyte
  p [outcome { f.sysseek(0) }, f.seek(0), f.sysseek(0)]
  p [f.nonblock?, f.read_nonblock(1), f.nonblock?]
  p outcome { f.send(:initialize, __FILE__, "rb") }
  f.close
  p outcome { f.send(:initialize, __FILE__, "rb") }
end

# A sleeping reader must never consume the next pipe opened on the same
# descriptor number. Feed the replacement pipe before joining the reader.
IO.pipe do |r, _|
  reader = Thread.new { outcome { r.sysread(1) } }
  Thread.pass until reader.stop?
  r.close
  IO.pipe do |next_r, next_w|
    next_w.write("x")
    next_w.close
    p [reader.value, next_r.read]
  end
end
p outcome { File.binread(__FILE__, 1, -1) }
p outcome { IO.select(nil, nil, nil, Float::NAN) }
p IO.instance_method(:tty?) == IO.instance_method(:isatty)

# Buffered input skips the wait but still reports the rest of the sets.
IO.pipe do |r, w|
  r.ungetbyte(65)
  p IO.select([r], [w], nil, 0) == [[r], [w], []]
  p outcome { IO.select([r], [Object.new], nil, 0) }
  r.getbyte
  w.sync = false
  w.write("x")
  p [IO.select(nil, [w], nil, 0) == [[], [w], []], !!r.wait_readable(0)]
  w.flush
  p r.getbyte
end

class WaitProbe
  def block(*) = nil
  def unblock(*) = nil
  def kernel_sleep(*) = nil
  def fiber_interrupt(*) = nil
  def io_wait(io, events, timeout)
    Fiber.yield [io, events, timeout]
  end
end

IO.pipe do |r, w|
  Fiber.set_scheduler(WaitProbe.new)
  begin
    [[r, :wait_readable, 1], [w, :wait_writable, 4]].each do |io, operation, event|
      f = Fiber.new(blocking: false) { io.public_send(operation, 3) }
      obj, mask, timeout = f.resume
      p [obj.equal?(io), mask == event, timeout, f.resume(mask).equal?(io)]
    end
  ensure
    Fiber.set_scheduler(nil)
  end
end
