require "pathname"
pa = Pathname.new("/usr/local/lib/ruby.rb")
p pa.basename, pa.dirname, pa.extname, pa.basename(".rb").to_s
p pa.parent.parent, pa.absolute?, Pathname("a/b").relative?
p (Pathname("/a") + "b/c").to_s, Pathname("/a/b/../c").cleanpath, Pathname("a//b/./c/").cleanpath
p Pathname("/a/b/c").relative_path_from(Pathname("/a/x")).to_s
p Pathname("a/b/c").each_filename.to_a, Pathname("/x/y").descend.map(&:to_s)
p Pathname("foo.txt").sub_ext(".rb"), Pathname("/tmp").join("x", "y").to_s
p Pathname(".").exist?, Pathname("/").root?, Pathname("a") <=> Pathname("b")
p Pathname("a/b").ascend.map(&:to_s)
