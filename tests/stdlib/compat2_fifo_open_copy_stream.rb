# File.open on a FIFO from two threads must not block every thread (ruby/spec
# core/file/open "on a FIFO"); IO.copy_stream to STDOUT is unbuffered (core/io/copy_stream).
require "tmpdir"
Dir.mktmpdir do |d|
  fifo = File.join(d, "f")
  File.mkfifo(fifo)
  w = Thread.new { f = File.open(fifo, "w"); n = f.syswrite("hello"); f.close; n }
  r = Thread.new { f = File.open(fifo, "r"); s = f.sysread(5); f.close; s }
  p [w.value, r.value]
end
rb = ENV["RUBY"] || RbConfig.ruby
IO.popen([rb, "-e", "IO.copy_stream(STDIN, STDOUT)"], "r+") do |io|
  io.write("bar")
  p io.read(3)
end
