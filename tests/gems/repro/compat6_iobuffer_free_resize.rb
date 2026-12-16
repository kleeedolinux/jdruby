# core/io/buffer/resize_spec: IO::Buffer.for(str).free then resize(10) dumped core on the
# compat6 final candidate (after yj9's copy-on-write strings).
b = IO::Buffer.for("test")
p b.size
b.free
p b.null?
b.resize(10)
p b.size, b.internal?, b.mapped?
b2 = IO::Buffer.new(4)
b2.resize(0)
p b2.size
