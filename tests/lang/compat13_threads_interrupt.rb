# Delivery of asynchronous exceptions across nested masks and yielding fibers.
events = []
Thread.handle_interrupt(RuntimeError => :never) do
  target = Thread.current
  Thread.new { target.raise "remote" }.join
  events << [Thread.pending_interrupt?, target.pending_interrupt?(RuntimeError),
             target.pending_interrupt?(ArgumentError)]
  begin
    Thread.handle_interrupt(StandardError => :immediate) { events << :before_check }
  rescue RuntimeError => e
    events << e.message
  end
  events << Thread.pending_interrupt?
end
p events

events.clear
begin
  Thread.handle_interrupt(StandardError => :never, RuntimeError => :on_blocking) do
    Thread.current.raise "at blocking"
    Thread.pass
    events << :passed
    begin
      Queue.new.pop(timeout: 0.05)
    rescue RuntimeError => e
      events << e.message
    end
    Thread.current.raise ArgumentError, "at exit"
    raise "synchronous"
  end
rescue ArgumentError => e
  events << e.message
end
p events

# A remote raise takes its cause from the caller.
t = Thread.new do
  begin
    raise "inner"
  rescue
    begin
      sleep
    rescue ArgumentError => e
      [e.message, e.cause&.message]
    end
  end
end
Thread.pass until t.stop?
begin
  raise "outer"
rescue
  t.raise ArgumentError, "sent"
end
p t.value
begin
  raise RangeError
rescue
  begin
    Thread.current.raise
  rescue RuntimeError => e
    p [e.class, e.message]
  end
end

# An escaping SystemExit both interrupts main and stays with the worker.
ready = Queue.new
t = Thread.new { ready.pop; exit 42 }
begin
  ready << true
  sleep
rescue SystemExit => e
  p [:main, e.status]
end
begin
  t.value
rescue SystemExit => e
  p [:worker, e.status]
end
