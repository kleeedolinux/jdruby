# Dir#fileno / Dir.fchdir / Dir#seek (CRuby 4.0.9)
require "tmpdir"
Dir.mktmpdir do |d|
  real = File.realpath(d)
  Dir.mkdir(File.join(d, "sub"))
  dir = Dir.new(d)
  p dir.fileno.is_a?(Integer), dir.fileno == dir.fileno
  here = Dir.pwd
  p Dir.fchdir(dir.fileno) { Dir.pwd == real }
  p Dir.pwd == here
  p Dir.fchdir(dir.fileno)
  p Dir.pwd == real
  Dir.chdir(here)
  begin
    Dir.fchdir(-1)
  rescue SystemCallError => e
    p e.class, e.message
  end
  p dir.read.class
  pos = dir.tell
  a = dir.read
  p dir.seek(pos).equal?(dir), dir.read == a
  dir.close
  p((dir.fileno rescue $!.class))
end
