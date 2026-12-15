# rubocop: run on one file in-process (offenses as JSON-ish lines)
require "tmpdir"
require "rubocop"
Dir.mktmpdir do |d|
  f = "#{d}/x.rb"
  File.write(f, "def f( a )\n  return a+1\nend\n")
  File.write("#{d}/.rubocop.yml", "AllCops:\n  NewCops: disable\n  SuggestExtensions: false\n")
  Dir.chdir(d) do
    out = StringIO.new
    $stdout = out
    rc = RuboCop::CLI.new.run(["--format", "emacs", "--cache", "false", "x.rb"])
    $stdout = STDOUT
    puts rc, out.string.lines.map { _1.sub(/^.*x\.rb:/, "x.rb:") }.sort.first(8)
  end
end
