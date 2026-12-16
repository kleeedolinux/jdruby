# ENV iterators without a block return an Enumerator over ENV; Fiber#inspect location/status
ENV["C1X"] = "1"
e = ENV.delete_if
p e.class
e.each { |k, _| k == "C1X" }
p ENV["C1X"]
ENV["C1Y"] = "2"
p ENV.reject!.each { |k, _| k == "C1Y" }.equal?(ENV), ENV["C1Y"]
f = Fiber.new { }
p f.inspect.sub(/0x\h+/, "X")
Thread.new { p Fiber.current.inspect.sub(/0x\h+/, "X") }.join
f.resume
p f.inspect.sub(/0x\h+/, "X")
