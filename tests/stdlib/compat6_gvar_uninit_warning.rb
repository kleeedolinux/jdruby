# Reading an uninitialized global variable warns under $VERBOSE = true, through $stderr.write
# (rspec-support StdErrSplitter: `true unless $undefined` must produce a warning).
class Capture
  attr_reader :lines
  def initialize = (@lines = [])
  def write(*s) = (@lines.concat(s.map(&:to_s)); s.sum(&:size))
end
cap = Capture.new
$stderr = cap
$VERBOSE = true
x = true unless $c6_undefined_a
$VERBOSE = false
y = $c6_undefined_b
$VERBOSE = nil
z = $c6_undefined_c
$VERBOSE = true
$c6_set = 1
w = $c6_set
v = defined?($c6_undefined_d)
# a /o regexp (compiled once: the runtime caches it in a hidden global) does not warn
3.times { |i| "a#{i}" =~ /a#{i}/o }
$stderr = STDERR
p cap.lines.map { |l| l.sub(/\A.*?:\d+: /, "") }
p [x, y, z, w, v]
