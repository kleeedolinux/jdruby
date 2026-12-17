require "coverage"
p Coverage.supported?(:eval), Coverage.supported?(:lines)
Coverage.start(lines: true, eval: true)
eval("Object.new\n" * 3, binding, "test9.rb", 1)
eval("x = 1\nx + 1\n", binding, "test9b.rb", 1)
r = Coverage.result
p r["test9.rb"], r["test9b.rb"]
Coverage.start(lines: true)
eval("Object.new\n", binding, "test9c.rb", 1)
p Coverage.result["test9c.rb"]
