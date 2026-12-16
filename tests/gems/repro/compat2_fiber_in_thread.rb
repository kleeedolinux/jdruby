# compat2: a Fiber that blocks inside a green thread (ruby/spec core/thread/kill
# "kills the entire thread when a fiber is active", core/mutex/lock fibers).
rec = nil
t = Thread.new do
  Fiber.new { sleep }.resume
  rec = :fiber_resumed
end
$stderr.puts "1"
Thread.pass while t.status and t.status != "sleep"
$stderr.puts "2 #{t.status}"
t.kill
$stderr.puts "3"
t.join
$stderr.puts "4"
p rec, t.status
