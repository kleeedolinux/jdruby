require "minitest"
require "minitest/mock"
f = File.open(File::NULL, "w")
def m(io)
  w = io.write_nonblock("boo", exception: false)
  [:wrote, w]
rescue EOFError, Errno::ECONNRESET => e
  [:gone, e.class]
end
f.stub(:write_nonblock, proc { raise(EOFError, "foo") }) do
  p m(f)
end
p m(f)
o = Object.new
def o.client_gone = :real
n = 0
o.stub(:client_gone, proc { n += 1 }) { o.client_gone }
p n
