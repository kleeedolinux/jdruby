# compat7: Thread#backtrace_locations
def c7_bl(*a) = Thread.current.backtrace_locations(*a)
l = c7_bl
p l.class, l.all? { |x| x.instance_of?(Thread::Backtrace::Location) }
p l[0].to_s.sub(/^.*\//, ""), l[1].to_s.sub(/^.*\//, "")
p c7_bl(1).map(&:to_s) == c7_bl[1..].map(&:to_s)
p c7_bl(100), c7_bl(c7_bl.length).size - 0 rescue p $!
p Thread.current.backtrace_locations(1..-1).map(&:to_s) == caller_locations(0..-1).map(&:to_s)
[[-1], [0, -1]].each { |a| begin; Thread.current.backtrace_locations(*a); rescue ArgumentError => e; p e.message; end }
p Thread.new { Thread.current.backtrace_locations.size > 0 }.value
p Thread.current.backtrace_locations(0..0)[0].label
p Thread.current.backtrace(1).size == Thread.current.backtrace.size - 1, Thread.current.backtrace(0, 1).size, Thread.current.backtrace(0..0)[0].sub(/^.*\//, "")
