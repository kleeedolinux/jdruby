def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
require "stringio"
t { io = StringIO.new("line1\nline2\nline3"); [io.gets, io.gets(chomp: true), io.read, io.eof?, io.gets, io.pos, io.lineno] }
t { io = StringIO.new("abc"); [io.read(2), io.read(5), io.read(1), io.read, io.getc, io.rewind, io.getc, io.pos] }
t { io = StringIO.new; io.puts "a", ["b", "c"]; io.print "d", 1; io << :e; io.printf("%03d", 5); io.write("x", "y"); io.putc "z"; io.string }
t { io = StringIO.new("hello"); io.seek(2); [io.read, io.tap { _1.seek(-2, IO::SEEK_END) rescue _1.seek(3) }.read, io.size] }
t { io = StringIO.new("a\nb\nc\n"); [io.readlines, StringIO.new("x\ny").each_line.to_a, StringIO.new("p,q").each_line(",").to_a, StringIO.new("a\nb").readlines(chomp: true)] }
t { io = StringIO.new("data"); io.close; [io.closed?, (io.read rescue $!.class)] }
t { io = StringIO.new(+"abcdef"); io.pos = 2; io.write("XY"); [io.string, io.pos, io.read] }
t { io = StringIO.new("x"); io.string = "new"; [io.read, io.string, io.tty?, io.sync, io.fileno] }
t { io = StringIO.new("one\ntwo\n"); r = []; io.each_line { |l| r << l.chomp }; [r, io.eof?] }
old = $stdout; buf = StringIO.new; $stdout = buf; puts "captured"; print "x"; p 1; $stdout = old
t { buf.string }
t { StringIO.new("abc").readline; StringIO.new("").readline }
t { [StringIO.new("ab").each_char.to_a, StringIO.new("ab").getbyte, StringIO.new("q").readchar, StringIO.new("").read, StringIO.new("").read(1)] }
