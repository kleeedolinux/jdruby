# IO.popen("-") fork form: child stdin/stdout are the pipe, child sees nil.
r = IO.popen("-", "r+") do |io|
  if io
    io.puts "ping"
    io.close_write
    io.read
  else
    l = $stdin.gets
    $stdout.print "child got #{l}"
    $stdout.flush
  end
end
p r, $?.success?
io = IO.popen("-")
if io
  p io.read, io.close, $?.exitstatus
else
  print "no block"
  $stdout.flush
  exit! 3
end
