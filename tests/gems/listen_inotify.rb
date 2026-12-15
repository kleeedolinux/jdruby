# listen (rb-inotify over jdruby's built-in FFI, default gem ffi-1.17.99): a file created in a
# watched directory must reach the callback. Run with a Gemfile/GEM_HOME that has listen.
require "listen"
require "tmpdir"
require "fileutils"
dir = Dir.mktmpdir("jdlisten")
got = Queue.new
l = Listen.to(dir, latency: 0.05) { |mod, add, rem| got << [mod, add, rem] }
l.start
sleep 0.5
File.write(File.join(dir, "a.txt"), "hi")
ev = nil
begin
  require "timeout"
  Timeout.timeout(10) { ev = got.pop }
rescue Timeout::Error
end
l.stop
FileUtils.rm_rf(dir)
puts "adapter=#{Listen::Adapter.select.name}"
if ev && ev[1].any? { |f| f.end_with?("a.txt") }
  puts "listen ok #{ev[1].map { |f| File.basename(f) }.inspect}"
else
  puts "listen FAIL #{ev.inspect}"
  exit 1
end
