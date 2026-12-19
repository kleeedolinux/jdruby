require "compat13_interrupt"

[false, true].each do |delay|
  ready, signal = IO.pipe
  io = IO.for_fd(C13Interrupt.make_epoll)
  worker = Thread.new do
    C13Interrupt.wait_io(io.fileno, signal.fileno, delay)
  rescue ArgumentError => e
    e.message
  ensure
    io.close
  end
  ready.read(1)
  if delay
    worker.kill
  else
    worker.raise(ArgumentError, "interrupted")
  end
  p [!worker.join(2).nil?, worker.value, io.closed?]
  ready.close
  signal.close
end

# An uninterruptible C callback may depend on another Ruby thread to
# finish. Thread#kill cannot stop other threads from making progress.
ready, signal = IO.pipe
reader, writer = IO.pipe
worker = Thread.new do
  C13Interrupt.wait_custom(reader.fileno, signal.fileno)
ensure
  reader.close
end
ready.read(1)
worker.kill
Thread.pass
writer.write("x")
writer.close
p [worker.value, reader.closed?]
ready.close
signal.close

# Exercise termination at process exit with a worker in epoll_wait.
ready, signal = IO.pipe
io = IO.for_fd(C13Interrupt.make_epoll)
worker = Thread.new do
  C13Interrupt.wait_io(io.fileno, signal.fileno, false)
ensure
  io.close
  puts "closed"
end
ready.read(1)
at_exit { p [:at_exit, worker.alive?] }
