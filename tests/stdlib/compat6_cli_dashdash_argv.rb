# `ruby -e code -- args`: every word after `--` is ARGV, options included.
require "rbconfig"
[
  ["-e", "p ARGV", "--", "--seed", "7"],
  ["-e", "p ARGV", "--", "-x"],
  ["-e", "p ARGV", "a", "--", "b"],
  ["-e", "p ARGV", "--"],
].each do |args|
  puts IO.popen([RbConfig.ruby, *args], &:read)
end
