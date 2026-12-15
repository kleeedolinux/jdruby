require "stringio"
io = StringIO.new(+"line1\nline2\nline3")
p io.gets, io.read(3), io.pos, io.eof?, io.readlines
io.rewind
p io.each_line.map(&:chomp), io.getc, io.string.size
w = StringIO.new
w.puts "a", 1; w.print "b"; w << "c"; w.printf("%03d", 7); w.write("x", "y")
p w.string, w.pos
w.truncate(2); p w.string
s = StringIO.new(+"hello")
s.seek(2); p s.read; s.seek(-2, IO::SEEK_END); p s.read
s.ungetc("Z"); p s.read
p StringIO.new("ab\ncd").each_char.to_a, StringIO.new("abc").read_nonblock(2)
r = StringIO.new("x")
p r.readchar, (r.readchar rescue $!.class)
p StringIO.new("a b").gets(" "), StringIO.new(+"q").tap { |x| x.close }.closed?
f = StringIO.new("frozen".freeze)
p (f.write("x") rescue $!.class)
p StringIO.new("abc").each_byte.to_a, StringIO.new("12\n34").lineno
