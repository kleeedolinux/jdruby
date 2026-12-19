# IO.copy_stream and StringIO use the same buffer through repeated reads.
require "stringio"
require "tempfile"
require "fcntl"

def outcome
  yield
rescue StandardError, NotImplementedError => error
  error.class
end

Tempfile.create("jd-copy-source") do |src|
  src.write("abc\ndef\n1234")
  src.rewind
  src.getbyte
  dst = Tempfile.new("jd-copy-dest")
  begin
    dst.write("prefix")
    p IO.copy_stream(src, dst, 5, 2)
    p [src.pos, src.read(3), dst.pos, File.binread(dst.path)]
    p [IO.copy_stream(src, dst, 2), src.pos, dst.pos, File.binread(dst.path)]
  ensure
    dst.close!
  end
end

class PartialSource
  attr_reader :calls
  def initialize
    @data = StringIO.new("abcdefghij")
    @calls = []
  end
  def readpartial(size, buffer)
    @calls << size
    @data.readpartial([size, 3].min, buffer)
  end
end
src = PartialSource.new
dest = StringIO.new
p [IO.copy_stream(src, dest, 8), src.calls, dest.string]
p outcome { IO.copy_stream(src, dest, 2, 1) }

io = StringIO.new(+"a", "w", binmode: true)
p [io.external_encoding.name, outcome { io.close_read }]
p [io.close_write, io.close_write, io.closed?]
io = StringIO.new(+"a", "r")
p [outcome { io.close_write }, io.close_read, io.close_read]
p outcome { io.fcntl }
p outcome { io.freeze.set_encoding_by_bom }
[:readpartial, :sysread, :read_nonblock].each do |method|
  io = StringIO.new(+"abc")
  p [method, outcome { io.public_send(method, 1, "".freeze) }, io.pos]
  io.read
  data = +"stale"
  p [outcome { io.public_send(method, 1, data) }, data]
end

source = StringIO.new(+"abc")
wrapper = Object.new
wrapper.define_singleton_method(:to_strio) { source }
target = StringIO.new.reopen(wrapper)
p [target.read(2), source.pos, source.read(1)]
target.rewind
byte = Object.new
def byte.to_int = 0x141
p [target.putc(byte).equal?(byte), target.string]

[:write, :syswrite, :write_nonblock].each do |method|
  io = StringIO.new.set_encoding(Encoding::UTF_16BE)
  io.public_send(method, "abc")
  io.public_send(method, "!".b)
  p [method, io.string.bytes]
end

separator = Object.new
calls = 0
separator.define_singleton_method(:to_str) { calls += 1; "|" }
io = StringIO.new(+"a|b|c")
p [io.each_line(separator, 3, chomp: true).to_a, calls]

text = +"abc"
IO::Buffer.for(text) do |buffer|
  p outcome { text[0] = "x" }
  buffer.set_string("Z", 1)
  p [text, text.dup << "!"]
end
text[0] = "y"
p text

# A fragment ending at the limit is not a complete line. A limit in
# the middle of a character is extended to the character boundary.
Tempfile.create("jd-lines") do |file|
  file.binmode
  file.write("abc\n\u3042xy\n".b)
  file.rewind
  file.set_encoding("UTF-8")
  p [file.gets(2), file.lineno, file.gets(2), file.lineno]
  p [file.gets(nil, 1), file.lineno, file.gets(10), file.lineno]
  file.rewind
  limit = Object.new
  def limit.to_str = nil
  def limit.to_int = 2
  p [file.gets(limit), file.lineno]
  p outcome { file.gets("\xff".b) }
end

["UTF-8", "EUC-JP", "Shift_JIS", "UTF-16LE", "UTF-32BE"].each do |name|
  char = "\u3042".encode(name)
  sio = StringIO.new(char * 2)
  p [name, sio.getc == char, sio.pos, sio.each_char.to_a == [char]]
  IO.pipe do |r, w|
    r.binmode
    r.set_encoding(name)
    r.timeout = 0.1
    w.write(char.b)
    p [name, outcome { r.getc == char }]
    w.write(char.b)
    w.close
    p [r.gets(nil, 1) == char, r.lineno, r.eof?]
  end
end
IO.pipe do |r, w|
  r.set_encoding("UTF-8")
  w.write("\xF0\x90".b)
  w.close
  p [r.getc.bytes, r.getc]
end

IO.pipe do |r, w|
  w.sync = false
  w.write("first")
  w.sync = true
  p r.read_nonblock(8, exception: false)
  w.write("x")
  p r.read_nonblock(8, exception: false)
  arg = +""
  p [w.fcntl(Fcntl::F_GETFD, arg) == w.fcntl(Fcntl::F_GETFD, nil), arg.bytes]
  p [w.fcntl(Fcntl::F_GETFD, true) == w.fcntl(Fcntl::F_GETFD, false),
     outcome { w.fcntl }, outcome { w.fcntl(Fcntl::F_GETFD, "".freeze) }]
  fd = w.fcntl(Fcntl::F_DUPFD, 3)
  IO.open(fd) { |copy| p copy.close_on_exec? }
end

# Linux can shrink an empty pipe to one page. Let the first flush time
# out after writing a prefix, drain the pipe, and retry exactly once.
IO.pipe do |r, w|
  capacity = outcome { w.fcntl(Fcntl::F_SETPIPE_SZ, 4096) }
  if capacity == 4096
    w.timeout = 0.01
    w.sync = false
    data = "a" * 4096 + "b" * 2048
    bytes = w.write(data)
    failed = outcome { w.flush; :ok }
    head = r.read_nonblock(8192, exception: false)
    flushed = outcome { w.flush; :ok }
    tail = r.read_nonblock(8192, exception: false)
    p [bytes, failed, flushed, head.to_s + tail.to_s == data]
  end
end

Tempfile.create("jd-tell") do |f|
  f.write("abcdef")
  p [f.tell, File.binread(f.path)]
  f.rewind
  f.getbyte
  f.flush
  p [f.sysread(1), f.pos]
  where = Object.new
  def where.to_int = 1
  p [f.seek(1, where), f.pos, f.send(:pos=, where)]
  p [:bogus, "SET", nil, 2**35].map { |whence| outcome { f.seek(1, whence) } }
  p [File.write(f.path, "new", nil), File.read(f.path)]
  p [File.binwrite(f.path, "X", 1), File.read(f.path)]
  p [File.binwrite(f.path, "x", nil), File.read(f.path)]
end

if File.exist?("/dev/full")
  io = File.open("/dev/full", "w")
  io.write("abc")
  p [outcome { io.flush; :ok }, outcome { io.flush; :ok }, outcome { io.close }, io.closed?]
end

["UTF-16BE", "Shift_JIS", "EUC-JP"].each do |enc|
  IO.pipe do |r, w|
    text = "\u3042\u3044".encode(enc)
    p [w.putc(text).equal?(text), w.close, r.read.b == "\u3042".encode(enc).b]
  end
end
