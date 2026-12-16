# IO#wait (Ruby 3 form) with IO::READABLE / WRITABLE / PRIORITY event bits and an Integer
# timeout; the older symbol forms (pg's async connect polls with wait(WRITABLE | PRIORITY, t))
require "io/wait"
p [IO::READABLE, IO::PRIORITY, IO::WRITABLE]
r, w = IO.pipe
p w.wait(IO::WRITABLE, 1)
p w.wait(IO::WRITABLE | IO::PRIORITY, 1)
p r.wait(IO::READABLE, 0)
p r.wait(IO::READABLE, 0.05)
w.write "x"
p r.wait(IO::READABLE | IO::PRIORITY, 1)
p r.wait(1).equal?(r), r.wait(0.1, :read).equal?(r), w.wait(:write, 0.1).equal?(w)
p r.read(1)
p r.wait(0)
w.close
p r.wait(IO::READABLE, 1)
begin
  r.wait(0, :bogus)
rescue ArgumentError => e
  p e.message
end
