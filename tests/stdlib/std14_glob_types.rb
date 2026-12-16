# Dir.glob over files, dirs, symlinks (to dirs, to files, dangling), dotfiles, ** and braces
require "tmpdir"
require "fileutils"
Dir.mktmpdir do |d|
  Dir.chdir(d) do
    FileUtils.mkdir_p(%w[a/b/c a/.h x])
    %w[a/1.rb a/b/2.rb a/b/c/3.erb a/.h/4.rb x/5.rb a/.dot.rb].each { File.write(_1, "") }
    File.symlink("../x", "a/lx")         # link to a dir
    File.symlink("1.rb", "a/l1.rb")      # link to a file
    File.symlink("nope", "a/dangle.rb")  # dangling
    pats = ["**/*.rb", "a/**/*", "a/*/", "a/*/*.rb", "**/", "a/**/*.{rb,erb}", "a/l*", "a/lx/*",
            "*/*", "a/**/.*", "a/{b,lx}/**/*.rb", "a/b/c/3.erb", "a/dangle.rb", "a/nope", "**"]
    pats.each { |pt| p [pt, Dir.glob(pt)] }
    p Dir.glob("**/*.rb", File::FNM_DOTMATCH)
    p Dir.glob("*", base: "a")
    p Dir.glob("**/*", base: "a/b")
    p Dir["a/*.rb", "x/*"]
  end
end
Dir.mktmpdir { |t| Dir.chdir(t) { File.write("ga", ""); File.write("g2.rb", ""); p Dir.glob("{ga,ga}"); p Dir.glob("g{a,a}"); p Dir.glob("{g*,ga}") } }
p Dir.glob("/")
p Dir.glob("/tmp/")
p Dir.glob("{/tmp,/tmp}/")
