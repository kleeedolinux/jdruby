# cg18: `jdruby build` of a script using stdlib files (embedded) and a
# stdlib C extension (json/ext/parser.so: embedded, extracted on require).
require "json"
require "set"
require "optparse"
require "ostruct"

opts = {}
OptionParser.new { |o| o.on("-n N", Integer) { |v| opts[:n] = v } }.parse!(%w[-n 7])
s = Set.new([3, 1, 2, 3])
os = OpenStruct.new(a: 1, b: [s.size, opts[:n]])
puts JSON.generate(os.to_h)
puts JSON.pretty_generate({ "k" => s.to_a.sort })
puts JSON.parse('[1, {"z": "w"}]', symbolize_names: true).inspect
puts $LOADED_FEATURES.any? { |f| f.end_with?("/json/common.rb") }
