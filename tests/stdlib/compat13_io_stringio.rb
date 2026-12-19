require "stringio"

def outcome
  yield
rescue => error
  error.class
end

io = StringIO.new(+"abc")
copy = io.dup
other = StringIO.new.reopen(copy)
p [copy.getbyte, other.getc, io.pos, copy.string.equal?(io.string)]
copy.close_read
other.close
p [io.closed?, copy.closed_read?, copy.closed_write?, other.closed?, io.read]
io.reopen(+"body")
p [other.closed?, copy.closed_read?, other.string, io.pos]
copy << "!"
p [io.string, io.pos]
io.close
p [io.closed?, copy.closed?, copy.string]
escaped = StringIO.open(+"shared") { |s| s.dup }
p [escaped.closed?, escaped.string]
p [outcome { StringIO.allocate.pos }, outcome { StringIO.new.freeze.pos }]

class SubStream < StringIO
  def initialize(value:, &blk)
    super(+"#{value} #{!!blk}")
  end
  def write(x) = super("<#{x}>")
  def read(n) = super(n)&.upcase
end
p SubStream.open(value: "abc") { |s| [s.readpartial(3), s.sysread(2), s.string] }
stream = SubStream.open(value: "abc")
p [stream.syswrite("x"), stream.write_nonblock("y"), (stream << "z").string]

sink = StringIO.new(nil)
p [sink.string, sink.external_encoding, sink.eof?, sink.size, sink.write("a"), sink.pos]
p [sink.read, sink.read(0), sink.read(1), sink.gets, sink.ungetc(9), sink.getbyte, sink.truncate(2)]
p [outcome { sink.read_nonblock(1) }, outcome { sink.read_nonblock(1, exception: nil) }, sink.read_nonblock(1, exception: false)]
io = StringIO.new(+"abcd")
p [io.seek(8, nil), io.read(0), io.pos, io.read, io.pos, io.read(1), io.pos]
p [io.write(""), io.string, io.pos, outcome { io.seek(2, :END) }]
p [io.seek(StringIO::MAX_LENGTH), outcome { io.seek(1, IO::SEEK_CUR) }, io.pos, io.read, io.pos]
io.rewind
buf = +"old"
p [io.pread(2, 1, buf).equal?(buf), buf, buf.encoding, io.pos]
p [io.pread(0, -1, buf).equal?(buf), buf]
p [outcome { io.pread(-1, 0) }, outcome { io.pread(2, -1) }, outcome { io.pread(1, 4) }]
p [outcome { io.seek }, outcome { io.seek(0, 0, 0) }, outcome { io.read_nonblock }]
io = StringIO.new(+"abc", "r:ISO-8859-1")
p [io.external_encoding, io.string.encoding, io.read.encoding, io.read.encoding]
io.rewind
buf = +""
p [io.read(nil, buf).encoding, io.read(nil, buf).encoding, io.read(0, buf).equal?(buf), buf.encoding]

[0x3042, -1, 2**100, "abc".encode("UTF-16BE"), nil].each do |v|
  [:ungetc, :ungetbyte].each do |m|
    s = StringIO.new(+"xy")
    s.pos = 1
    p [m, outcome { s.send(m, v) }, s.pos, s.string.bytes]
  end
end
[:ungetbyte, :ungetc].each do |m|
  io = StringIO.new("abc".freeze)
  io.pos = 1
  p [m, outcome { io.send(m, "a") }, outcome { io.send(m, nil) }, io.pos]
end

io = StringIO.new(+"\n\nhello\r\n\r\n\nworld\n")
p [io.gets("", chomp: true), io.pos, io.gets("", chomp: true)]
io = StringIO.new(+"abc\ndef")
p [io.gets(1), io.lineno, io.gets(0), io.lineno, io.gets(1), io.lineno, io.gets, io.lineno]
p [io.gets(nil, chomp: true), io.gets(0), io.pos, outcome { io.gets(foo: true) }]
io = StringIO.new("あb".encode("Shift_JIS"))
p [io.gets(1).bytes, io.lineno, io.gets(1).bytes, io.lineno]
io = StringIO.new("a\nb\n".encode("UTF-16BE"))
p [outcome { io.gets("\n") }, io.readlines(chomp: true).map(&:bytes)]
io = StringIO.new(+"\xef\xbb\xbfhello".b, "rb:BOM|UTF-8")
p [io.external_encoding, io.string.encoding, io.pos, io.read]
io = StringIO.new(+"line\n".b, "r")
io.set_encoding("UTF-8")
p [io.string.encoding, io.external_encoding, io.gets.encoding]
