# yj11: stores and pushes into packed (fixnum / float) Arrays from JIT code.
a = Array.new(1_000_000) { |i| i }
f = Array.new(1_000_000) { |i| i * 0.5 }
t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
10.times do
  i = 0
  while i < 1_000_000
    a[i] = a[i] + 1
    f[i] = f[i] * 1.0
    i += 1
  end
end
b = [0]
2_000_000.times { |i| b << i }
t = Process.clock_gettime(Process::CLOCK_MONOTONIC) - t
p a.sum, f.sum.round, b.size
STDERR.puts "store #{t.round(3)}s"
