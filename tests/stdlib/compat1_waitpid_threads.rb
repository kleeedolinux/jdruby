# Process.wait(pid) must let other threads run: the child only exits after a thread of
# the parent answers it (Rails' test Parallelization: workers talk to the parent's DRb
# server thread while the parent waits for them).
$stdout.sync = true
req_r, req_w = IO.pipe
ans_r, ans_w = IO.pipe
pid = fork do
  req_r.close
  ans_w.close
  req_w.write("ping\n")
  exit!(ans_r.gets == "pong\n" ? 7 : 1)
end
req_w.close
ans_r.close
server = Thread.new do
  line = req_r.gets
  ans_w.write(line == "ping\n" ? "pong\n" : "no\n")
  ans_w.close
  :served
end
Process.wait(pid)
p $?.exitstatus
p server.value
pid2 = spawn("true")
p Process.wait2(pid2)[1].success?
p system("exit 3"), $?.exitstatus
