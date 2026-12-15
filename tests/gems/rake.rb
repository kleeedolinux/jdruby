# rake: define and invoke tasks (deps, args, file tasks) in-process
require "rake"
require "tmpdir"
include Rake::DSL
$o = []
task(:a) { $o << :a }
task(b: :a) { $o << :b }
task(:c, [:n]) { |_, args| $o << "c#{args[:n]}" }
Rake::Task[:b].invoke
Rake::Task[:c].invoke("7")
Dir.mktmpdir do |d|
  src, dst = "#{d}/in.txt", "#{d}/out.txt"
  File.write(src, "x")
  file(dst => src) { File.write(dst, File.read(src) * 2) }
  Rake::Task[dst].invoke
  $o << File.read(dst)
end
p $o, Rake::Task.tasks.size >= 4
