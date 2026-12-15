require "benchmark"
require "timeout"
t = Benchmark.realtime { 1000.times { } }
p t.is_a?(Float), t >= 0
tms = Benchmark.measure { 100.times { "x" * 10 } }
p tms.class, tms.real >= 0, Benchmark::CAPTION
r = Timeout.timeout(5) { :done }
p r
begin
  Timeout.timeout(0.2) { sleep 3 }
rescue Timeout::Error => e
  p e.class, e.message
end
begin
  Timeout.timeout(0.1, ArgumentError, "custom") { sleep 2 }
rescue ArgumentError => e
  p e.message
end
p Timeout.timeout(nil) { 7 }
