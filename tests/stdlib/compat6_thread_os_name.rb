# Thread#name= is visible as an OS thread name in /proc/self/task/*/comm while the
# thread runs (puma test_thread_name_linux); long names are cut to 15 bytes.
def comms
  Dir.glob("/proc/self/task/*/comm").map { |f| File.read(f).strip rescue nil }.compact
end
q = Queue.new
t = Thread.new do
  Thread.current.name = "puma tst tp 001"
  q << comms.include?("puma tst tp 001")
  Thread.current.name = "a-very-long-thread-name-here"
  q << comms.include?("a-very-long-thr")
end
p q.pop, q.pop
t.join
p t.name
p comms.include?("puma tst tp 001")
Thread.current.name = "main-x"
p comms.include?("main-x")
p Thread.current.name
