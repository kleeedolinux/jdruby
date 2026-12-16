#: (Float, Float, Float, Float) -> Float
def poly(x, a, b, c) = ((a * x + b) * x + c) * x

def bench(n)
  s = 0.0
  i = 0
  x = 0.5
  while i < n
    s += poly(x, 1.5, -0.25, 0.125)
    x += 0.000001
    i += 1
  end
  s
end

t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
r = bench(ARGV[0].to_i)
t1 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
r2 = bench(ARGV[0].to_i)
t2 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
STDERR.puts "first #{((t1 - t) * 1000).round} ms, second call #{((t2 - t1) * 1000).round} ms"
p (r + r2).round(3)
