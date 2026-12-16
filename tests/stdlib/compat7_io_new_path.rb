# compat7: IO.new(fd, path:/autoclose:) without a mode takes the descriptor's access mode;
# IO#inspect of a closed IO without a path is "#<IO:(closed)>".
require "tmpdir"
Dir.mktmpdir do |d|
  path = File.join(d, "a.txt")
  File.open(path, "w") do |f|
    io = IO.new(f.fileno, path: f.path, autoclose: false)
    p io.path == f.path
    io.write("hi")
    io.flush
    p io.inspect == "#<IO:#{path}>"
  end
  p File.read(path)
  fd = IO.sysopen(path, "r")
  io = IO.open(fd)
  p io.inspect == "#<IO:fd #{fd}>"
  io.close
  p io.inspect
  fd = IO.sysopen(path, "r")
  io = IO.open(fd, path: "x")
  io.close
  p io.inspect
  fd = IO.sysopen(path, "w")
  begin
    IO.new(fd, "r")
  rescue SystemCallError => e
    p e.class
  end
  IO.new(fd, "w").close
end
