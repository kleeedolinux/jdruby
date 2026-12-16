# Tail byteslices of a big String: CRuby shares the buffer (O(1) each); a copying
# implementation is O(n) each (puma test_write_nonblock_retry_delivers_data_once: 16 MB
# written in 16 KB steps via data.byteslice(n..-1) timed out at 10 s).
s = Random.new(42).bytes(16 * 1024 * 1024)
t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
n = 0
while n < s.bytesize
  x = s.byteslice(n..-1)
  n += 16 * 1024
end
dt = Process.clock_gettime(Process::CLOCK_MONOTONIC) - t
p x.bytesize
puts "elapsed #{dt.round(2)} s (CRuby ~0.00)"
