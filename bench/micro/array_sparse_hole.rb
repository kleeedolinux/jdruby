# ax1: one element at index 50_000_000, then 1000 scattered stores and reads.
# A dense Array needs 400 MB for this; a sparse one a few kilobytes.
t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
a = []
a[50_000_000] = 1
1000.times { |i| a[(i * 49_999) % 50_000_000] = i }
s = 0
1000.times { |i| s += a[(i * 49_999) % 50_000_000] }
200_000.times { |i| s += 1 if a[i * 250] }
s += a.size + a.count(nil) + a.compact.size + a.last
a << 5
s += a[-1] + a.length
b = Array.new(20_000_000)
b[19_999_999] = 3
s += b.size + b[-1] + b.count(nil)
p s
ms = ((Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0) * 1000).round(1)
rss = File.read("/proc/self/status")[/VmHWM:\s+(\d+)/, 1].to_i / 1024 rescue rss = 0
STDERR.puts "array_sparse_hole: #{ms} ms, peak #{rss} MB"
