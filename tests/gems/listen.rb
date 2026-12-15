# listen: watch a temp dir (rb-inotify through ffi on Linux, else polling), see one add + modify
require "listen"
require "tmpdir"
dir = Dir.mktmpdir
ev = Queue.new
l = Listen.to(dir, latency: 0.1, force_polling: ENV["POLL"] == "1") { |m, a, r| ev << [m.size, a.size, r.size] }
l.start
sleep 0.5
File.write("#{dir}/x.txt", "1")
got = []
t = Time.now
(got << ev.pop(timeout: 0.2)).compact! while got.sum { _1[1] }.zero? && Time.now - t < 5
p got.sum { _1[1] } >= 1
l.stop
p Listen::VERSION.class
