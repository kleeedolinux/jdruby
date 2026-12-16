# yj10 micro benchmarks: queue push/shift, middle insert/splice, String []=,
# sparse fill, fixnum sum, float dot. usage: ruby bench/yj10_micro.rb <name>
t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
r = case ARGV[0]
when "queue"
  q = []; s = 0
  10_000_000.times { |i| q.push(i); s += q.shift if q.size > 100 }
  s
when "splice"
  a = (1..20_000).to_a; s = 0
  20_000.times { |i| a[i % 1000, 1] = [i, i]; a.delete_at(0); s += a[500] }
  s
when "strset"
  b = "x" * 100_000; s = 0
  20_000.times { |i| b[i % 5000, 3] = "abcd"; b[0, 1] = ""; s += b.getbyte(i % 100) }
  s
when "sparse"
  a = []; 2000.times { |i| a[i * 997] = i }; a.compact.sum
when "sum"
  a = (1..1_000_000).to_a; s = 0; 20.times { s += a.sum }; s
when "dot"
  x = Array.new(1_000_000) { |i| i * 0.5 }; y = x.reverse; d = 0.0
  5.times { i = 0; while i < x.size; d += x[i] * y[i]; i += 1; end }; d
end
p r
STDERR.puts format("%s %.3fs", ARGV[0], Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0)
