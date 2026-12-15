# pry, non-interactive: eval lines through a Pry instance with StringIO output, binding locals,
# show-source / ls commands
require "pry"
require "stringio"
out = StringIO.new
x = 41
pr = Pry.new(output: out, input: StringIO.new(""), color: false, pager: false, target: binding)
pr.eval("y = x + 1")
pr.eval("y * 2")
p pr.last_result
pr.eval("ls -l")
pr.eval("def hi = :hi")
pr.eval("show-source hi")
p out.string.include?("def hi = :hi"), out.string.include?("x")
p Pry::VERSION.split(".").size
