# STDOUT write on a closed pipe: Errno::EPIPE carrying SIGPIPE (CRuby rb_sys_fail_on_write):
# rescuable, and the process dies of SIGPIPE when it is not rescued; other IOs: plain EPIPE
require "rbconfig"
ruby = RbConfig.ruby
err = "/tmp/compat8_sigpipe_#{Process.pid}.err"
IO.popen([ruby, "-e", "loop { puts :ok }"], "r", err: err) do |io|
  p io.gets
  io.close
end
st = $?
p st.success?, st.signaled?
p Signal.signame(st.termsig) if st.signaled?
p File.read(err)
IO.popen([ruby, "-e", "begin; loop { $stdout.write(%(ok\\n)) }; rescue SystemCallError => e; $stderr.puts e.class; end"], "r", err: err) do |io|
  p io.gets
  io.close
end
p $?.success?, $?.signaled?, File.read(err)
IO.popen([ruby, "-e", "STDOUT.sync = true; t = Thread.new { begin; loop { print 1 }; rescue => e; $stderr.puts e.class; end }; t.join"], "r", err: err) do |io|
  io.read(1)
  io.close
end
p $?.signaled?, File.read(err)
File.delete(err)
r, w = IO.pipe
r.close
begin
  w.write("x")
rescue => e
  p e.class
end
