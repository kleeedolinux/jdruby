def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { t = Thread.new { 1 + 2 }; [t.value, t.join.class, t.alive?, t.status] }
t { ts = (1..3).map { |i| Thread.new(i) { |x| x * 10 } }; ts.map(&:value) }
t { m = Mutex.new; c = 0; (1..5).map { Thread.new { m.synchronize { c += 1 } } }.each(&:join); c }
t { q = Queue.new; [(q << 1).class, q.push(2).size, q.size, q.pop, q.shift, q.empty?, q.closed?] }
t { q = Queue.new; q.close; [q.pop, q.closed?] }
t { q = Queue.new; q.pop(true) }
t { sq = SizedQueue.new(2); sq << 1; sq << 2; [sq.max, sq.size, sq.pop] }
t { t = Thread.new { raise ArgumentError, "in thread" }; t.report_on_exception = false rescue nil; t.join }
t { m = Mutex.new; [m.locked?, m.try_lock, m.locked?, m.owned?, m.unlock.class, m.locked?] }
t { m = Mutex.new; m.lock; m.lock }
t { Thread.current["k"] = 1; [Thread.current[:k], Thread.current.key?(:k), Thread.main == Thread.current] }
t { [Thread.current.name, Thread.current.thread_variable_set(:a, 2), Thread.current.thread_variable_get(:a)] }
t { lazy = Thread.new { Thread.current[:x] = :inner; Thread.current[:x] }; [lazy.value, Thread.current[:x]] }
t { r = []; th = 3.times.map { |i| Thread.new { r << i } }; th.each(&:join); r.sort }
