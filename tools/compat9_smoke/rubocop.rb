# compat9 gem smoke: RuboCop on a small source (offenses + autocorrect) through its API
require "rubocop"
require "tmpdir"
dir = Dir.mktmpdir
f = File.join(dir, "t9.rb")
File.write(f, "def foo( a )\n  x = 1\n  return a+1\nend\n")
File.write(File.join(dir, ".rubocop.yml"), "AllCops:\n  NewCops: disable\n  SuggestExtensions: false\n")
Dir.chdir(dir) do
  out = StringIO.new
  $stdout = out
  rc = RuboCop::CLI.new.run(["--format", "emacs", "--no-color", "--cache", "false", "t9.rb"])
  $stdout = STDOUT
  puts "rc=#{rc}"
  puts out.string.lines.map { |l| l.sub(dir + "/", "") }.sort
  $stdout = StringIO.new
  RuboCop::CLI.new.run(["-a", "--cache", "false", "--format", "quiet", "t9.rb"])
  $stdout = STDOUT
  puts File.read("t9.rb")
end
