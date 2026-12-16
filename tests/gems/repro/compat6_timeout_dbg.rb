require "timeout"
$stdout.sync = true
r, w = IO.pipe
t = Thread.new do
  Timeout.timeout(0.3) { r.read(1) }
rescue Timeout::Error => e
  p [:t_got, e.class]
end
sleep 1
Thread.list.each { |x| p [x.name, x.status, x == t]; puts (x.backtrace || [])[0, 6] }
p t.join(1)
