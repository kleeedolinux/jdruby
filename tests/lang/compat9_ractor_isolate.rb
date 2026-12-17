$VERBOSE = nil
Warning[:experimental] = false
def try
  yield
rescue ArgumentError => e
  puts "#{e.class}: #{e.message}"
end
a = 1
b = 2
try { Ractor.new { a } }
try { Ractor.new { b = 3; a } }
try { Ractor.new { [1].each { |x| x + a + b } } }
try { p Ractor.new { c = 1; [2].map { |y| y + c } }.value }
try { p Ractor.new(a) { |x| x + 1 }.value }
def m(v)
  w = v
  Ractor.new { w }
end
try { m(5) }
try { p Ractor.new { for i in [1, 2] do; end; i }.value }
try { p Ractor.new { _ = 1; 7 }.value }
c = 3
try { x = 0; Ractor.new { y = 1; -> { x + y } } }
