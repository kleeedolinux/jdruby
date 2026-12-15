require "open3"
out, st = Open3.capture2("echo hi; echo there")
p out, st.success?, st.exitstatus
o, e, s = Open3.capture3("sh -c 'echo out; echo err >&2; exit 3'")
p o, e, s.exitstatus
o, s = Open3.capture2e("sh -c 'echo a; echo b >&2'")
p o.lines.sort, s.success?
p `echo back`, $?.exitstatus, $?.class
p system("true"), system("false"), system("exit 2"), $?.exitstatus
p system("definitely-not-a-command-xyz"), system("echo", "multi", "args")
IO.popen(["echo", "arr"]) { |io| p io.read }
p IO.popen("cat", "r+") { |io| io.write "z"; io.close_write; io.read }
p IO.popen({ "JDV" => "envval" }, "echo $JDV").read
pid = Process.spawn("sh", "-c", "exit 4")
Process.wait(pid)
p $?.exitstatus, $?.pid == pid
r, w = IO.pipe
pid = spawn("echo piped", out: w)
w.close
Process.wait(pid)
p r.read
pid = spawn({ "X" => "1" }, "sh -c 'exit $X'", err: File::NULL)
_, st = Process.wait2(pid)
p st.exitstatus, st.to_s.sub(/\d+/, "N")
pid = fork { exit 7 }
Process.wait(pid)
p $?.exitstatus
begin
  spawn("no-such-prog-xyz")
rescue SystemCallError => e
  p e.class
end
p Process.pid.is_a?(Integer), Process.clock_gettime(Process::CLOCK_MONOTONIC).is_a?(Float)
