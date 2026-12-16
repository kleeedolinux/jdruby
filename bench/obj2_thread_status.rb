# obj2: Thread#status of a runnable thread that only passes is "run"; blocked is "sleep".
t = Thread.new { loop { Thread.pass } }
Thread.pass while t.status && t.status != "run"
p t.status
t.kill; t.join
p t.status
q = Queue.new
t2 = Thread.new { q.pop }
Thread.pass until t2.status == "sleep"
p t2.status
q << 1
t2.join
p t2.status
p Thread.new { raise "x" rescue nil; 1 }.join.status
