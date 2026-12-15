def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
require "stringio"
t { io = StringIO.new("a,b\nc,d\n"); io.each_line.map { |l| l.chomp.split(",") } }
t { io = StringIO.new("one two"); [io.read(3), io.read(1), io.read(10), io.read(1), io.read] }
t { io = StringIO.new(+""); io.write("abc"); io.rewind; io.write("X"); [io.string, io.pos] }
t { io = StringIO.new("abc"); io.seek(0, IO::SEEK_END); io.write("d"); [io.string, io.size] }
t { io = StringIO.new("abc", "a"); io.write("z"); io.string }
t { io = StringIO.new("abc"); [io.getc, io.ungetc("q"), io.read] }
t { io = StringIO.new("x\ny\n"); [io.readline, io.readline, (io.readline rescue $!.class)] }
t { io = StringIO.new("abc"); io.truncate(1); io.string }
t { io = StringIO.new("data".freeze); io.write("x") }
t { io = StringIO.new("p\n\nq\n"); io.gets("") }
t { io = StringIO.new("abcdef"); [io.gets("c"), io.gets(nil), io.gets] }
t { io = StringIO.new("12345"); [io.gets(2), io.gets(2), io.gets(2), io.gets(2)] }
t { StringIO.open("q") { |s| s.read.upcase } }
t { io = StringIO.new; $stderr = io; warn "warned"; $stderr = STDERR; io.string }
t { io = StringIO.new; io.print("a", "b"); io.puts; io.puts([]); io.puts(nil); io.string }
