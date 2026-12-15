# Process.respond_to?(:fork) / Kernel#fork consistency (IO::Buffer specs guard on it)
p Process.respond_to?(:fork), Kernel.respond_to?(:fork, true), respond_to?(:fork, true)
p Process.method(:fork).arity rescue p $!.class
r, w = IO.pipe
pid = fork { r.close; w.write "child"; w.close; exit!(0) }
w.close
p r.read, Process.wait2(pid)[1].success?
