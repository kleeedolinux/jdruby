# After fork only the calling Ractor executes in the child.
Warning[:experimental] = false
r = Ractor.new { Ractor.receive }
port = Ractor::Port.new
r.monitor(port)
reader, writer = IO.pipe
pid = fork do
  reader.close
  result = [r.value, r.default_port.closed?, Ractor.count]
  begin
    r << 1
  rescue Ractor::ClosedError => e
    result << [e.class, e.message]
  end
  writer.puts(result.inspect)
  writer.close
end
writer.close
puts reader.read
reader.close
p Process.waitpid2(pid).last.success?
# Count the blocked Ractor in the parent while its lifetime is explicit.
p Ractor.count
r << 22
value = r.value
notice = port.receive
# CRuby can publish the exit notice just before removing the Ractor from
# the live list. Check the final count after teardown, with a bounded wait.
deadline = Process.clock_gettime(Process::CLOCK_MONOTONIC) + 5
while Ractor.count != 1 && Process.clock_gettime(Process::CLOCK_MONOTONIC) < deadline
  Thread.pass
end
p [value, notice, Ractor.count]
p Ractor.new {
  begin
    nested_pid = Process.fork {}
    Process.wait(nested_pid)
    :allowed
  rescue Ractor::IsolationError => e
    [e.class, e.message]
  end
}.value
