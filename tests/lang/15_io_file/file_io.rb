require "tmpdir"
dir = Dir.mktmpdir("jdr")
path = File.join(dir, "t.txt")
File.write(path, "line1\nline2\nline3\n")
p File.exist?(path), File.file?(path), File.directory?(dir), File.size(path), File.basename(path), File.extname(path), File.basename(path, ".txt")
p File.read(path), File.readlines(path), File.readlines(path, chomp: true), File.foreach(path).map(&:chomp), IO.readlines(path).size
File.open(path, "a") { |f| f.puts "line4"; f.write("x", "y"); f.print "z\n"; f << "w" << "\n" }
File.open(path) do |f|
  p f.gets, f.readline, f.read(3), f.eof?, f.each_line.to_a, f.eof?, f.gets, f.lineno
end
f = File.new(path, "w")
f.printf("%d-%s\n", 1, "a")
f.close
p f.closed?, File.read(path), File.zero?(path), File.dirname("/a/b/c.rb"), File.join("a", "b", "c"), File.expand_path("x", "/tmp"), File.split("/a/b")
File.rename(path, path + ".bak")
p Dir.children(dir), Dir.entries(dir).sort, Dir.glob(File.join(dir, "*")).map { |x| File.basename(x) }, Dir.exist?(dir)
File.delete(path + ".bak")
Dir.mkdir(File.join(dir, "sub"))
p Dir.empty?(File.join(dir, "sub")), (File.read(path) rescue $!.class), File.exist?(path)
Dir.rmdir(File.join(dir, "sub")); Dir.rmdir(dir)
$stdout.puts "stdout"; STDOUT.print "a", "b\n"; $stdout.write("w\n"); $stdout << "c" << "\n"; $stdout.printf("%03d\n", 7); $stderr.puts "to stderr"
p $stdout.sync, $stdout.fileno, $stdin.fileno, $stderr.fileno, $stdout.tty?, STDOUT.class, $0.class, $PROGRAM_NAME == $0, ARGV, __FILE__.end_with?("file_io.rb")
require "stringio"
io = StringIO.new("a\nb\n")
p io.gets, io.read, io.eof?, io.string
out = StringIO.new
out.puts "x"; out.print 1, 2; out << "y"
p out.string, ENV["HOME"].class, ENV.fetch("NOPE_X", "dflt"), ENV.key?("PATH"), Dir.pwd.class
