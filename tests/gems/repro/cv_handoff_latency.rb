# Thread hand-off latency (puma's ThreadPool: Mutex + ConditionVariable + Queue, and
# IO.select on a socket pair). CRuby: each line well under 1 s.
require "socket"
m = Mutex.new
cv = ConditionVariable.new
todo = []
done = Queue.new
w = Thread.new do
  loop do
    job = m.synchronize do
      cv.wait(m, 5) while todo.empty?
      todo.shift
    end
    break if job == :stop
    done << job
  end
end
t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
500.times do |i|
  m.synchronize { todo << i; cv.signal }
  done.pop
end
m.synchronize { todo << :stop; cv.signal }
w.join
printf("cv handoff 500: %.3fs\n", Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0)
a, b = UNIXSocket.pair
r = Thread.new { 500.times { IO.select([b], nil, nil, 5); b.read(1) } }
t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
500.times { a.write("x"); Thread.pass }
r.join
printf("select handoff 500: %.3fs\n", Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0)
