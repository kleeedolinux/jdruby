require "compat13_native"

p C13Native.alone
tasks = 3.times.map do |i|
  proc do
    t = Thread.current
    n = 0
    callback = proc do
      n += 1
      [Thread.current == t, i, n]
    end
    [C13Native.alone, C13Native.roundtrip(callback, false), t[:roundtrip]]
  end
end
threads = tasks.map { |task| C13Native.start(task) }
p threads.map { |t| [t.class, t.value] }
p [C13Native.alone, Thread.current[:roundtrip]]
p [C13Native.roundtrip(proc { :direct }, true), Thread.current[:roundtrip]]
begin
  C13Native.roundtrip(proc { raise ArgumentError, "reentry" }, false)
rescue ArgumentError => e
  p [e.class, e.message]
end

[false, true].each do |run|
  task = proc { C13Native.nap }
  t = C13Native.start(task)
  Thread.pass until t.stop?
  p [C13Native.wake(t, run) == t, t.value]
  begin
    C13Native.wake(t, run)
  rescue ThreadError => e
    p e.class
  end
end

reader, writer = IO.pipe
t = Thread.new { C13Native.ready(reader.fileno, writer.fileno) }
Thread.pass until t.stop?
writer.write("x")
p t.value
reader.close
writer.close

signal, notifier = IO.pipe
reader, writer = IO.pipe
t = Thread.new do
  C13Native.deferred(notifier.fileno, reader.fileno, writer.fileno)
rescue ArgumentError => e
  e.message
ensure
  notifier.close
end
signal.read(1)
t.raise(ArgumentError, "cancelled")
p [t.value, signal.read]
signal.close
reader.close
writer.close
