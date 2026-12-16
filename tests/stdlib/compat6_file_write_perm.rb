# File.write / File.open honour the perm: option for new files (puma state_file 0640).
require "tmpdir"
old = File.umask(0o022)
Dir.mktmpdir("c6perm") do |d|
  f = File.join(d, "a")
  File.write(f, "x", mode: "wb:UTF-8", perm: 0o640)
  p File.stat(f).mode & 0o777
  g = File.join(d, "b")
  File.write(g, "x", perm: 0o600)
  p File.stat(g).mode & 0o777
  h = File.join(d, "c")
  File.open(h, "w", perm: 0o604) { |io| io << "y" }
  p File.stat(h).mode & 0o777
  i = File.join(d, "d")
  File.open(i, "w", 0o640) { |io| io << "y" }
  p File.stat(i).mode & 0o777
  j = File.join(d, "e")
  File.binwrite(j, "z", perm: 0o640) rescue p $!.class
  p File.exist?(j) && File.stat(j).mode & 0o777
  # existing file: perm does not change it
  File.write(f, "again", perm: 0o600)
  p File.stat(f).mode & 0o777
end
File.umask(old)
