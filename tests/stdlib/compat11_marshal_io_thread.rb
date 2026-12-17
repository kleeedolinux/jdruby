# compat11: Marshal.dump depth limit and port checks, IO.try_convert TypeError,
# Thread.ignore_deadlock / allocate / #fetch warning / each_caller_location message
$stderr = $stdout
h = {'one' => {'two' => {'three' => 0}}}
[[h, 3], [h, 4], [[h], 4], [[h], 5], [[], 0], [[], 1], [[[[]]], 1], [[[[]]], 2], [[[[]]], 3]].each do |o, l|
  Marshal.dump(o, l)
  p [l, :ok]
rescue ArgumentError => e
  p [l, e.message]
end
p Marshal.dump([[[]]], -1)
begin
  Marshal.dump("x", Object.new)
rescue TypeError => e
  p e.message
end
port = Object.new
def port.write(s) = (($w ||= []) << s.bytesize; s.bytesize)
def port.binmode = (($b = true); self)
Marshal.dump("test", port)
p $w, $b
o = Object.new
def o.to_io = "io"
begin
  IO.try_convert(o)
rescue TypeError => e
  p e.message
end
p IO.try_convert(Object.new), IO.try_convert($stdout).equal?($stdout)
p Thread.ignore_deadlock
Thread.ignore_deadlock = true
p Thread.ignore_deadlock
Thread.ignore_deadlock = false
begin
  Thread.allocate
rescue TypeError => e
  p e.message
end
p Thread.current.fetch(:nope, 1) { 2 }
def ecl = Thread.each_caller_location
begin
  ecl
rescue LocalJumpError => e
  p e.message
end
