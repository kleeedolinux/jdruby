# parallel-gem pattern without the gem: fork N workers first, each loops reading a job
# (Marshal) from its pipe and writing the result back; the parent drives each worker from
# its own Thread. CRuby: [[0, 0], [1, 1], [2, 4], [3, 9], [4, 16], [5, 25]] then :done
$stdout.sync = true
workers = 3.times.map do
  pr, cw = IO.pipe # parent -> child
  cr, pw = IO.pipe # child -> parent
  pid = fork do
    cw.close
    cr.close
    loop do
      job = begin
        Marshal.load(pr)
      rescue EOFError
        break
      end
      Marshal.dump(job * job, pw)
    end
    exit!(0)
  end
  pr.close
  pw.close
  [pid, cw, cr]
end
q = Queue.new
6.times { |i| q << i }
q.close
res = []
m = Mutex.new
ths = workers.map do |pid, w, r|
  Thread.new do
    while (i = q.pop)
      Marshal.dump(i, w)
      v = Marshal.load(r)
      m.synchronize { res << [i, v] }
    end
    w.close
  end
end
ths.each(&:join)
workers.each { |pid, _, _| Process.wait(pid) }
p res.sort
p :done
