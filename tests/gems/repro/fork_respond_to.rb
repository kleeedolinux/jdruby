# Process.respond_to?(:fork) must agree with whether fork works. CRuby (Linux): true true / child ok / true
p [Process.respond_to?(:fork), Kernel.respond_to?(:fork, true)]
pid = fork { exit!(7) }
Process.wait(pid)
puts($?.exitstatus == 7 ? "child ok" : "child bad #{$?.inspect}")
p Process.respond_to?(:_fork)
