# ERB-generated code under -w: no "possibly useless use of a variable in void context"
# (rspec-core turns warnings into failures; its formatters render ERB templates).
require "erb"
$VERBOSE = true
$stderr = $stdout
puts ERB.new("hi <%= 1 + 1 %> there\n<% x = 3 %><%= x %>").result(binding)
puts ERB.new("a <%= :b %>", trim_mode: "-").result
src = ERB.new("x<%= 1 %>").src
puts src.lines.size
eval("_erbout = +''; _erbout << 'a'; _erbout")
eval("y = 1\ny")
p eval("z = 1; z")
eval("w = 1\nw\nw = 2")
