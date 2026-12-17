# File path functions: encodings, separators (CRuby 4.0.9)
e = "foo/bar.rb".encode("EUC-JP")
p File.dirname(e).encoding, File.basename(e).encoding, File.extname(e).encoding
p File.split(e).map(&:encoding)
p File.join("foo".encode("EUC-JP"), "bar".encode("EUC-JP")).encoding
p File.join("foo", "bar").encoding
p File.basename("a/b.rb".b).encoding
p File.join("usr/", "//bin"), File.join("usr//", "/bin"), File.join("/", "/x"), File.join("a", "", "b")
p File.dirname("/////foo/bar/"), File.dirname("/////"), File.dirname("//foo//"), File.dirname("//a//b")
begin
  File.dirname("/foo/bar".encode("UTF-16LE"))
rescue => x
  p x.class, x.message
end
begin
  File.join("a", "b".encode("UTF-32BE"))
rescue => x
  p x.class
end
p File.expand_path("////some/path"), File.expand_path("//a/../b"), File.expand_path("/../..//x"), File.expand_path("//"), File.expand_path("/")
p File.absolute_path("///q/./r"), File.expand_path("a", "//base")
w = "/tmp/x".encode("Windows-1251")
p File.expand_path(w).encoding, File.absolute_path(w).encoding, File.path(w).encoding
p File.zero?("/nonexistent_c8"), File.method(:zero?) == File.method(:empty?)
p IO.instance_method(:to_path) == IO.instance_method(:path)
p (File.umask(1, 2) rescue $!.class)
p File.dirname("/a/b/c", 2), File.extname("a.rb"), File.extname(".bashrc"), File.extname("a.")
