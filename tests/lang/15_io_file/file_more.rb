def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
require "tmpdir"
require "fileutils"
Dir.mktmpdir do |d|
  f = File.join(d, "a.txt")
  File.write(f, "hello\nworld\n")
  p [File.size(f), File.read(f).lines.size, File.exist?(f), File.file?(f), File.directory?(d), File.basename(f, ".*"), File.extname("x.tar.gz")]
  File.open(f, "a") { |io| io.puts "more" }
  p File.readlines(f, chomp: true)
  p File.foreach(f).first, File.foreach(f).count
  File.open(f) { |io| p [io.gets, io.lineno, io.read(3), io.readline, io.eof?, io.path == f] }
  FileUtils.mkdir_p(File.join(d, "x/y/z"))
  FileUtils.touch(File.join(d, "x/y/z/t"))
  p Dir.glob(File.join(d, "**/*")).map { _1.delete_prefix(d) }.sort
  p Dir.children(File.join(d, "x")).sort, Dir.exist?(File.join(d, "x/y")), Dir.empty?(File.join(d, "x/y/z"))
  FileUtils.rm_rf(File.join(d, "x"))
  p Dir.children(d).sort
  File.rename(f, f + "2")
  p [File.exist?(f), File.exist?(f + "2")]
  begin; File.read(f); rescue Errno::ENOENT => e; p [e.class, e.message.include?("No such file"), e.errno]; end
  begin; Dir.mkdir(d); rescue SystemCallError => e; p e.class; end
  File.delete(f + "2")
  p Dir.children(d)
end
t { [File.join("a", "b"), File.join("a/", "/b"), File.dirname("/x/y.rb"), File.dirname("y.rb"), File.basename("/x/y.rb"), File.split("a/b/c"), File.extname(".bashrc"), File.expand_path("/a/../b")] }
t { [File.absolute_path?("/x"), File.absolute_path?("x"), File::SEPARATOR, File.basename("a/b/"), File.dirname("/"), File.dirname("a/b/"), File.extname("a.")] }
