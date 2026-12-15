# Baseline-tier probe: fib(32) only (cg16), best of 5 in ms.
def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)
10.times { fib(20) }
t = 5.times.map do
  t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  fib(32)
  (Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0) * 1000
end
puts format("fib32 %.1f ms", t.min)
