m = Thread.current
p __LINE__, Thread.main.equal?(m)
e = Enumerator.new { |y| y << Thread.current.equal?(m) }
p __LINE__, e.next
p __LINE__, Fiber.new { Thread.current.equal?(m) }.resume
p __LINE__, Thread.new { Thread.current.equal?(m) }.value
p __LINE__, m.backtrace.is_a?(Array), m.backtrace.size > 0
t = Thread.new { sleep }
sleep 0.05
p __LINE__, t.backtrace.size > 0
t.kill; t.join
