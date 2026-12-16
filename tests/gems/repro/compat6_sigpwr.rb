$stdout.sync = true
p Signal.list["PWR"]
begin
  Signal.trap("SIGPWR") { puts "got PWR"; Thread.list.each { |t| puts "T #{t.backtrace&.first}" } }
  Process.kill(:PWR, $$)
  sleep 0.3
rescue => e
  p e
end
t = Thread.new { sleep }
sleep 0.1
Process.kill(:PWR, $$)
sleep 0.3
p :done
