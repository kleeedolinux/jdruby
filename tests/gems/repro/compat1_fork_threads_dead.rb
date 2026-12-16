# After fork the child has only the forking thread (CRuby): other threads are dead there,
# their ensure blocks never run in the child, Thread#kill/join of them are no-ops.
# CRuby 4.0.9: [false, false] then "parent ok". jdruby: the copied thread is alive in the
# child and killing it runs its ensure -> here "ensure ran in child"; in Rails test
# Parallelization the worker's DRb.stop_service kills the copied DRb server thread whose
# ensure unlinks the PARENT's drbunix socket (workers then get ENOENT, shutdown hangs).
r, w = IO.pipe
t = Thread.new do
  sleep
ensure
  w.write("ensure ran in #{Process.pid == $parent ? 'parent' : 'child'}\n") if $parent
end
$parent = Process.pid
Thread.pass until t.status == "sleep"
pid = fork do
  w.write("#{[t.alive?, t.status].inspect}\n")
  t.kill
  t.join
  exit!(0)
end
Process.wait(pid)
$parent = nil
t.kill
t.join
w.close
print r.read
puts "parent ok"
