# yj9: IO::Buffer resize on Strings shared copy-on-write (compat6 25653:
# ruby/spec core/io/buffer/resize_spec.rb crashed after 9 examples)
def ex
  yield
rescue => e
  p [e.class, e.message]
ensure
  @buffer&.free
  @buffer = nil
end
ex { @buffer = IO::Buffer.new(4); @buffer.resize(IO::Buffer::PAGE_SIZE); p [@buffer.size, @buffer.internal?, @buffer.mapped?] }
ex { @buffer = IO::Buffer.new(IO::Buffer::PAGE_SIZE, IO::Buffer::MAPPED); @buffer.resize(4); p [@buffer.size, @buffer.internal?, @buffer.mapped?] }
ex { File.open(__FILE__, "r+") { |file| @buffer = IO::Buffer.map(file); begin; @buffer.resize(10); rescue => e; p e.class; end } }
ex do
  File.open(__FILE__, "r") do |file|
    @buffer = IO::Buffer.map(file, nil, 0, IO::Buffer::PRIVATE)
    @buffer.resize(10)
    p [@buffer.size, @buffer.get_string]
    @buffer.resize(12)
    p [@buffer.size, @buffer.get_string]
  end
end
ex { @buffer = IO::Buffer.for(+"test"); begin; @buffer.resize(10); rescue => e; p e.class; end }
ex { IO::Buffer.for(+"test") { |b| begin; b.resize(10); rescue => e; p e.class; end } }
ex { IO::Buffer.string(4) { |b| begin; b.resize(10); rescue => e; p e.class; end } }
ex { @buffer = IO::Buffer.new(0); @buffer.resize(IO::Buffer::PAGE_SIZE); p [@buffer.size, @buffer.internal?, @buffer.mapped?] }
ex { @buffer = IO::Buffer.for("test"); @buffer.free; @buffer.resize(10); p [@buffer.size, @buffer.internal?] }
ex { @buffer = IO::Buffer.new(4); @buffer.resize(0); p @buffer.null? }
ex { @buffer = IO::Buffer.new(4); @buffer.resize(10); @buffer.resize(27); @buffer.resize(1); p @buffer.size }
ex { @buffer = IO::Buffer.new(4); @buffer.set_string("test"); @buffer.resize(8); p @buffer.get_string }
path = "/tmp/yj9_cow_iobuf_#{$$}.txt"
File.write(path, "require_re" + "x" * 6000)
3.times do
  ex do
    File.open(path, "r") do |file|
      @buffer = IO::Buffer.map(file, nil, 0, IO::Buffer::PRIVATE)
      @buffer.resize(10)
      p [@buffer.size, @buffer.get_string]
      @buffer.resize(12)
      p [@buffer.size, @buffer.get_string]
    end
  end
end
File.delete(path)
GC.start
p :done
