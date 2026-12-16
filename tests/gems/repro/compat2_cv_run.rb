m = Mutex.new
cv = ConditionVariable.new
t = Thread.new { m.synchronize { cv.wait(m) }; :cv_woke }
$stderr.puts "a"
Thread.pass until t.status == "sleep"
$stderr.puts "b"
t.run
$stderr.puts "c"
p t.value
