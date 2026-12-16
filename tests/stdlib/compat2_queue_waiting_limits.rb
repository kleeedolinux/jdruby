# Queue#num_waiting, SizedQueue#<< with timeout:, Thread.main.status while it blocks,
# limit 0 / negative limits of IO.foreach and StringIO, spawn close_others: true
# (ruby/spec core/queue, core/sizedqueue, core/io/select, core/io/foreach,
# library/stringio, core/process/spawn: all timed out before).
require "stringio"
require "tempfile"
q = Queue.new
t = Thread.new { q.pop }
Thread.pass until t.status == "sleep" && q.num_waiting == 1
p q.num_waiting
q << 1
p t.value, q.num_waiting

sq = SizedQueue.new(1)
sq << 1
t = Thread.new { sq.send(:<<, 2, timeout: 5) }
Thread.pass until t.status == "sleep" && sq.num_waiting == 1
p sq.pop
p t.value.equal?(sq)

main = Thread.current
r, w = IO.pipe
t = Thread.new { Thread.pass until main.status == "sleep"; w.write "x" }
p IO.select([r], nil, nil, nil) == [[r], [], []]
t.join

f = Tempfile.new("c2")
f.write("a\nb\n")
f.close
begin
  IO.foreach(f.path, 0) {}
rescue ArgumentError => e
  p e.message
end
s = StringIO.new("ab\ncd\n")
begin
  s.readlines(0)
rescue ArgumentError => e
  p e.message
end
p StringIO.new("ab\ncd\n").readlines(-1)

r, w = IO.pipe
r.close_on_exec = false
w.close_on_exec = false
pid = Process.spawn("sleep 0.2", close_others: true)
w.close
p r.read(1)
Process.wait(pid)
