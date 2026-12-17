# cpx3: Dir.glob remembers the result of an absolute pattern while the directories it
# listed are unchanged (JDRUBY_GLOB_MEMO): every change must show in the next glob.
require "tmpdir"
require "fileutils"

Dir.mktmpdir("cpx3glob") do |root|
  root = File.realpath(root)
  FileUtils.mkdir_p(%w[app/models app/views/posts config lib/x].map { |d| File.join(root, d) })
  %w[app/models/a.rb app/models/b.rb app/views/posts/i.erb config/r.rb lib/x/y.rb lib/z.txt].each { |f| File.write(File.join(root, f), "1") }
  pats = ["#{root}/app/**/*.rb", "{#{root}/app/**/*.{rb,erb},#{root}/config/**/*.rb,#{root}/lib/**/*}", "#{root}/*", "#{root}/lib/x/y.rb", "#{root}/nope/**/*"]
  show = lambda do |tag|
    pats.each_with_index do |p, i|
      puts "#{tag} #{i}: #{Dir.glob(p).map { |x| x.delete_prefix(root) }.inspect}"
    end
    puts "#{tag} base: #{Dir.glob("**/*.rb", base: "#{root}/app").inspect}"
  end
  sleep 2.2 # directory timestamps settle: from here on results may be remembered
  show.call("first")
  show.call("again")
  File.write("#{root}/app/models/c.rb", "1")
  show.call("added")
  File.delete("#{root}/app/models/a.rb")
  show.call("deleted")
  File.rename("#{root}/app/models/b.rb", "#{root}/app/models/bb.rb")
  show.call("renamed")
  FileUtils.mkdir_p("#{root}/app/models/deep/er")
  File.write("#{root}/app/models/deep/er/d.rb", "1")
  show.call("newdir")
  FileUtils.rm_rf("#{root}/app/views")
  show.call("rmtree")
  FileUtils.mkdir_p("#{root}/nope/q")
  File.write("#{root}/nope/q/n.rb", "1")
  show.call("appeared")
  File.symlink("#{root}/lib", "#{root}/app/link")
  show.call("symlink")
  File.delete("#{root}/lib/x/y.rb")
  show.call("literal gone")
  sleep 2.2
  show.call("settled")
  show.call("settled again")
  File.write("#{root}/lib/x/late.rb", "1")
  show.call("late")
  FileUtils.rm_rf("#{root}/lib/x")
  File.write("#{root}/lib/x", "now a file")
  show.call("dir became file")
  Dir.chdir(root) do
    puts Dir.glob("app/**/*.rb").inspect
    File.write("app/models/rel.rb", "1")
    puts Dir.glob("app/**/*.rb").inspect
  end
end
