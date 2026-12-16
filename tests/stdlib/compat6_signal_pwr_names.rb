# SIGPWR / SIGSYS / SIGIO traps run and have names (puma's thread_status dump on SIGPWR).
$stdout.sync = true
p [29, 30, 31].map { |n| Signal.signame(n) }
p Signal.list.values_at("IO", "POLL", "PWR", "SYS")
got = []
old = Signal.trap("SIGPWR") { |n| got << [:pwr, n] }
p old
Process.kill(:PWR, $$)
sleep 0.2
Signal.trap(:IO) { |n| got << [:io, n] }
Process.kill(:POLL, $$)
sleep 0.2
t = Thread.new { sleep }
Process.kill("PWR", $$)
sleep 0.2
t.kill
p got
p Signal.trap(:PWR, "DEFAULT").class
