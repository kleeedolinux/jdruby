# cg19: `jdruby build --release` compiles every required file ahead of time;
# this app reaches json, set, optparse, erb, logger and time.
require "json"
require "set"
require "optparse"
require "erb"
require "logger"
require "time"
require "stringio"

opts = { n: 1 }
OptionParser.new { |o| o.on("-n N", Integer) { |v| opts[:n] = v } }.parse!(%w[-n 4])
s = Set.new([3, 1, 2, 3])
puts JSON.generate({ "n" => opts[:n], "s" => s.to_a.sort })
puts JSON.parse('{"a": [1, 2.5, null]}').inspect
puts ERB.new("<% 3.times do |i| %><%= i * opts[:n] %>,<% end %>").result(binding)
io = StringIO.new
log = Logger.new(io)
log.formatter = proc { |sev, _t, _p, msg| "#{sev}: #{msg}\n" }
log.info("hello")
log.debug("dbg")
print io.string
t = Time.iso8601("2024-02-29T12:34:56Z")
puts t.utc.iso8601, t.year, Time.parse("2001-02-03 04:05:06 UTC").to_i
puts $0 == __FILE__
