# a thread blocked in readpartial on a pipe wakes when bytes arrive while main sleeps
r, w = IO.pipe
got = []
t = Thread.new { got << r.readpartial(10) }
Thread.new { sleep 0.2; w.write("x") }
sleep 1
p got
# the same through IO.for_fd(fd, autoclose: false) of a nonblocking pipe written by a raw syscall
r2, w2 = IO.pipe
r3 = IO.for_fd(r2.fileno, autoclose: false)
got2 = []
Thread.new { got2 << r3.readpartial(10) }
Thread.new { sleep 0.2; w2.syswrite("y") }
sleep 1
p got2
