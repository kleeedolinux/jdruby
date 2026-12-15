require "optparse"
opts = {}
parser = OptionParser.new do |o|
  o.banner = "Usage: x [options]"
  o.on("-v", "--[no-]verbose", "Run verbosely") { |v| opts[:verbose] = v }
  o.on("-n", "--count N", Integer, "a count") { |v| opts[:count] = v }
  o.on("-l", "--list A,B", Array, "a list") { |v| opts[:list] = v }
  o.on("--level=LEVEL", %w[low high], "level") { |v| opts[:level] = v }
end
rest = parser.parse(%w[-v -n 3 file1 --list a,b,c --level high file2])
p opts, rest
p parser.parse(%w[--no-verbose]), opts[:verbose]
begin
  parser.parse(%w[--count abc])
rescue OptionParser::InvalidArgument => e
  p e.class, e.message
end
begin
  parser.parse(%w[--bogus])
rescue OptionParser::InvalidOption => e
  p e.message
end
puts parser.help
