require "tmpdir"
out = File.join(Dir.mktmpdir, "d9")
rd, wr = IO.pipe
pid = fork do
  rd.close
  parent = Process.pid
  r = Process.daemon(false, true)
  File.write(out, [r, Process.pid != parent, Process.getpgrp == Process.pid, Dir.pwd].inspect)
  wr.write "x"
  exit!(0)
end
wr.close
Process.wait(pid)
p $?.exitstatus
rd.read
sleep 0.05 until File.size?(out)
puts File.read(out)
%w[1 true].each do |a|
  begin
    Process.daemon(a == "1" ? 1 : "true")
  rescue ArgumentError => e
    puts e.message
  end
end
