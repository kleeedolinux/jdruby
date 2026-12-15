require "fileutils"
require "tmpdir"
Dir.mktmpdir("jdt") do |d|
  p File.directory?(d), File.basename(d).start_with?("jdt")
  FileUtils.mkdir_p(File.join(d, "a/b/c"))
  File.write(File.join(d, "a/b/c/f.txt"), "hi")
  FileUtils.cp(File.join(d, "a/b/c/f.txt"), File.join(d, "g.txt"))
  FileUtils.cp_r(File.join(d, "a"), File.join(d, "a2"))
  FileUtils.mv(File.join(d, "g.txt"), File.join(d, "h.txt"))
  FileUtils.touch(File.join(d, "t"))
  p Dir.glob("**/*", base: d).sort
  FileUtils.rm_rf(File.join(d, "a"))
  FileUtils.rm(File.join(d, "t"))
  p Dir.children(d).sort, File.read(File.join(d, "a2/b/c/f.txt"))
  FileUtils.ln_s(File.join(d, "h.txt"), File.join(d, "l"))
  p File.symlink?(File.join(d, "l")), FileUtils.compare_file(File.join(d, "h.txt"), File.join(d, "l"))
  FileUtils.cd(d) { p Dir.pwd == File.realpath(d) }
end
p Dir.tmpdir.is_a?(String)
