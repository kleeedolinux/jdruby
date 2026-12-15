require "monitor"
require "English"
require "find"
require "tsort"
m = Monitor.new
p m.synchronize { m.synchronize { :nested } }
class C; include MonitorMixin; def initialize; super(); end; def go = synchronize { 1 }; end
p C.new.go
"abc" =~ /b/
p $PREMATCH, $POSTMATCH, $PID.is_a?(Integer), $PROGRAM_NAME.is_a?(String)
Dir.chdir(__dir__) do
  p Find.find(".").select { |f| f == "./monitor_english_find.rb" }
end
class H < Hash
  include TSort
  alias tsort_each_node each_key
  def tsort_each_child(n, &b) = fetch(n).each(&b)
end
g = H[{ 1 => [2, 3], 2 => [3], 3 => [], 4 => [] }]
p g.tsort, g.strongly_connected_components
