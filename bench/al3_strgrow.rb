# al3: objects (and time) to build Strings by appends (view-buffer shape)
def cnt(label, n = 2000)
  yield; yield
  a = GC.stat(:total_allocated_objects)
  t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  n.times { yield }
  t = Process.clock_gettime(Process::CLOCK_MONOTONIC) - t
  printf("%-26s %7.2f objs  %6.1f us\n", label, (GC.stat(:total_allocated_objects) - a).to_f / n, t * 1e6 / n)
end
chunk = "<div class=\"post\">x</div>\n".freeze
cnt("700 B by 26 B appends") { b = String.new; 27.times { b << chunk } }
cnt("2.6 KB by 26 B appends") { b = String.new; 100.times { b << chunk } }
cnt("100 B by 10 B appends") { b = +""; 10.times { b << "0123456789" } }
cnt("50 KB by 26 B appends", 200) { b = String.new; 2000.times { b << chunk } }
cnt("+\"x\" << 30 B") { b = +"x"; b << "0123456789012345678901234567890" }
