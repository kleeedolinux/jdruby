# An uncaught SignalException ends the process by that signal after at_exit handlers
# (only Interrupt prints a report); puma's TERM trap raises SignalException "SIGTERM".
require "rbconfig"
[
  'at_exit { puts :at_exit }; raise SignalException, "TERM"',
  'Signal.trap(:TERM) { raise SignalException, "SIGTERM" }; Process.kill(:TERM, $$); sleep 2',
  'raise SignalException, "HUP"',
  'raise Interrupt',
  'begin; raise SignalException, "USR1"; rescue SignalException => e; p e.signo; end',
  'at_exit { exit 3 }; raise SignalException, "TERM"',
  'at_exit { puts "ae2:#{$!.class}:#{$!.status}" }; at_exit { puts "ae1:#{$!.class}:#{$!.signm}"; exit 143 }; raise SignalException, "SIGTERM"',
  'at_exit { p $!.class }; exit 4',
  'at_exit { p [$!.class, $!.message] }; raise "boom"',
  'at_exit { p $! }; :normal_end',
].each do |code|
  r, w = IO.pipe
  pid = spawn(RbConfig.ruby, "-e", code, out: w, err: w)
  w.close
  _, st = Process.wait2(pid)
  out = r.read.lines.map { |l| l.sub(/^-e:\d+:in [^:]*: /, "") }.join
  p [st.signaled?, st.termsig, st.exitstatus, out]
end
