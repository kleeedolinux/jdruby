# Two threads require the same slow file at once; the second must wait, not hang/double load.
# CRuby: loaded 1 / ok
$loads = 0
f = File.join(__dir__, "concurrent_require_lib.rb")
ts = 4.times.map { Thread.new { require f } }
ts.each { |t| t.join(5) or (puts "HANG"; exit 1) }
puts "loaded #{$loads}"
puts "ok"
