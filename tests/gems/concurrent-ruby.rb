require "concurrent"
f = Concurrent::Promises.future(2) { |x| x * 21 }
p f.value
a = Concurrent::AtomicFixnum.new(0)
pool = Concurrent::FixedThreadPool.new(4)
100.times { pool.post { a.increment } }
pool.shutdown; pool.wait_for_termination
p a.value
m = Concurrent::Map.new; m[:a] = 1; p m.compute_if_absent(:b) { 2 }, m.key?(:a)
d = Concurrent::Delay.new { :lazy }; p d.value
ev = Concurrent::Event.new; Thread.new { ev.set }; p ev.wait(2)
p Concurrent::Array.new([1, 2]).map { _1 * 2 }
