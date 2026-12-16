# A thread spinning in a tight block loop must not starve another thread (green-thread time
# slice). concurrent-ruby synchronization_spec 'older writes are always visible' hangs: the
# first run passes, the second (the loop now compiled) never lets t2 run. CRuby: prints true.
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
