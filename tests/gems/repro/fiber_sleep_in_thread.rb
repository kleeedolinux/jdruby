# sleep inside a Fiber that runs inside a non-main Thread. CRuby: ok 2 / done (fast)
t = Thread.new do
  f = Fiber.new do
    sleep 0.05
    Fiber.yield 1
    sleep 0.05
    2
  end
  f.resume
  f.resume
end
puts "ok #{t.join(5)&.value.inspect}"
q = Queue.new
t2 = Thread.new { Fiber.new { q.pop }.resume }
sleep 0.05
q << :x
t2.join(5) or puts "HANG queue pop in fiber"
puts "done"
