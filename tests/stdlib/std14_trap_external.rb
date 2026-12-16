# A child that traps INT/TERM and blocks (sleep / IO.select / Thread#join / Queue#pop) gets the
# trap run when another process signals it (puma in `rails server`; JDRuby runs it on a hidden
# dispatcher thread, CRuby on the main thread)
rb = ENV["STD14_RUBY"] || RbConfig.ruby
[["sleep", "sleep 5"], ["select", "r, = IO.pipe; IO.select([r], nil, nil, 5)"],
 ["join", "Thread.new { sleep 5 }.join"], ["queue", "Queue.new.pop(timeout: 5)"],
 ["thread_sleeps", "t = Thread.new { sleep 5 }; sleep 5"]].each do |name, block|
  %w[TERM INT].each do |sig|
    code = "Signal.trap(%q(#{sig})) { puts :trapped; $stdout.flush; exit!(3) }; " \
           "puts :ready; $stdout.flush; #{block}; puts :timeout"
    IO.popen([rb, "-e", code], err: [:child, :out]) do |io|
      io.gets
      sleep 0.3
      Process.kill(sig, io.pid)
      out = io.read
      Process.wait(io.pid)
      p [name, sig, out.split("\n"), $?.exitstatus, $?.termsig]
    end
  end
end
