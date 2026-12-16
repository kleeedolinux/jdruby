# A thread writing more than the pipe buffer (4 MB) while the main thread reads: the
# blocked write must let other threads run, and closing the read end gives the writer
# EPIPE (rack spec_multipart "excessive buffered mime data").
rd, wr = IO.pipe
wr.sync = true
t = Thread.new do
  begin
    3.times { wr.write("0" * 4 * 1024 * 1024) }
    wr.close
    :finished
  rescue Errno::EPIPE
    :epipe
  end
end
got = rd.read(5 * 1024 * 1024).bytesize
p got
rd.close
p t.value
r2, w2 = IO.pipe
t2 = Thread.new { w2.write("x" * 3_000_000); w2.close; :ok }
p r2.read.bytesize, t2.value
