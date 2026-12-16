require "stringio"
def t
  yield
rescue => e
  "#{e.class}: #{e.message}"
end
s = +"example"
io = StringIO.new(s, IO::RDWR | IO::TRUNC)
p [s, io.closed_read?, io.closed_write?]
p t { StringIO.new("frozen".freeze, "w") }
