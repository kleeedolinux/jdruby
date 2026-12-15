require "dotenv"
require "tmpdir"
Dir.mktmpdir do |d|
  File.write("#{d}/.env", "A=1\nB=\"two words\"\n# c\nC=${A}x\nexport D=4\n")
  Dotenv.load("#{d}/.env")
  p ENV.values_at("A", "B", "C", "D")
  p Dotenv.parse("#{d}/.env")
end
