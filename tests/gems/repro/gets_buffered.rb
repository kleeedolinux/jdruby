# redis-client pipelining against a stub server: two commands arrive in one write; the server's
# second `gets` must return the already-buffered line instead of waiting for the fd
# (writer still open). CRuby: "a\n" "3\n" "xyz" "b\n" :done
require "socket"
r, w = UNIXSocket.pair
w.write("a\n3\nxyz\nb\n")
th = Thread.new do
  p r.gets, r.gets
  p r.read(3)
  r.read(1)
  p r.gets
  :done
end
p th.join(3) ? th.value : :HANG
