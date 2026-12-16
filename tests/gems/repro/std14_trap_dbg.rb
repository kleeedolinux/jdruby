Signal.trap("USR1") { $stderr.puts "TRAPPED in #{Thread.current == Thread.main ? :main : :other}" }
t = JDRuby::SignalDispatch.instance_variable_get(:@thread)
$stderr.puts [t.status, Signal.__jd_sigpipe].inspect
system("kill -USR1 #{Process.pid}")
sleep 0.5
$stderr.puts [t.status, t.alive?].inspect
begin
  t.join(0.1)
rescue Exception => e
  $stderr.puts "dispatcher died: #{e.class}: #{e.message}"
end
