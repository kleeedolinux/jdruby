# compat9 gem smoke: SimpleCov line coverage of a small file (uses Coverage)
require "simplecov"
require "tmpdir"
dir = Dir.mktmpdir
File.write(File.join(dir, "lib9.rb"), "def a9(x)\n  if x > 1\n    :big\n  else\n    :small\n  end\nend\n")
SimpleCov.root(dir)
SimpleCov.coverage_dir(File.join(dir, "cov"))
SimpleCov.formatters = []
SimpleCov.start { add_filter "/never/" }
load File.join(dir, "lib9.rb")
a9(5)
r = SimpleCov.result
f = r.files.find { |x| x.filename.end_with?("lib9.rb") }
p f && f.coverage_data["lines"]
p f && [f.covered_lines.size, f.missed_lines.size]
