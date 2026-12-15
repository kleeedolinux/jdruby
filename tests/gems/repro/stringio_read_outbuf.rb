# activestorage Blob#compute_checksum_in_chunks + DiskService#upload on a StringIO.
# CRuby: "Hello world!" / "Hello world!" / nil / "Hello world!"
require "stringio"
io = StringIO.new("Hello world!")
buf = "".b
r = io.read(5 * 1024 * 1024, buf)
p buf
p r
p io.read(10, buf)
io.rewind
f = File.join(__dir__, "stringio_read_outbuf.tmp")
IO.copy_stream(io, f)
p File.binread(f)
File.delete(f)
