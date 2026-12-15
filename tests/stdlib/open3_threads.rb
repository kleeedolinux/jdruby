# Open3 calls that need a concurrently running reader thread.
require "open3"
o, s = Open3.capture2("tr a-z A-Z", stdin_data: "abc")
p o, s.success?
Open3.popen3("cat") { |i, oo, _ee, t| i.puts "x"; i.close; p oo.read, t.value.success? }
o, e, s = Open3.capture3("cat; echo err >&2", stdin_data: "in")
p o, e, s.exitstatus
