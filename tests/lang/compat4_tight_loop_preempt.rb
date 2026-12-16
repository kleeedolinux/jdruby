# A thread spinning in a tight loop must not starve another thread (green-thread time
# slice). concurrent-ruby synchronization_spec 'older writes are always visible' hung.
class Store3; attr_accessor :a, :b; end
2.times do
  s = Store3.new
  s.a = s.b = 0
  stop = false
  t1 = Thread.new { 1_000_000_000.times { |i| s.a = i; s.b = i; break if stop } }
  t2 = Thread.new { 10.times.map { Thread.pass; s.b <= s.a } }
  r = t2.value.all?
  stop = true
  t1.join
  p r
end
# while loop (no block yield): preempted at the loop back edge
stop = false
n = 0
t1 = Thread.new { i = 0; while !stop; i += 1; end; i > 0 }
t2 = Thread.new { 3.times { Thread.pass; n += 1 }; n }
p t2.value
stop = true
p t1.value
# until/loop with a begin..end while
stop = false
t3 = Thread.new { x = 0; begin; x += 1; end until stop; :ok }
sleep 0.01
stop = true
p t3.value
