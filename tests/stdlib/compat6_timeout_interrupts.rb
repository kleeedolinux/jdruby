# Timeout.timeout interrupts the thread that called it, whatever it is doing
# (sleep, blocking read, queue pop, busy loop), never a bystander thread.
require "timeout"
$stdout.sync = true

def run(name)
  t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  begin
    Timeout.timeout(0.2) { yield }
    p [name, :finished]
  rescue Timeout::Error => e
    dt = Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0
    p [name, e.class, e.message, dt < 3]
  end
end

bystander_hit = false
by = Thread.new do
  loop { sleep 0.02 }
rescue Exception
  bystander_hit = true
end

r, w = IO.pipe
run(:sleep) { sleep 5 }
run(:pipe_read) { r.read(1) }
run(:queue_pop) { Queue.new.pop }
run(:busy) { x = 0; loop { x += 1 } }
run(:mutex_cv) { m = Mutex.new; cv = ConditionVariable.new; m.synchronize { cv.wait(m) } }
run(:nested) { Timeout.timeout(5) { sleep 5 } }
p(Timeout.timeout(1) { :value })

t = Thread.new { run(:in_thread) { r.read(1) } }
t.join
begin
  Timeout.timeout(0.1, ArgumentError, "custom") { sleep 2 }
rescue ArgumentError => e
  p [e.class, e.message]
end
p bystander_hit
p by.alive?
by.kill
