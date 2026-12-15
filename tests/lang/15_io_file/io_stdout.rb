def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
$stdout.puts "a", "b"
$stdout.print "c", "d", "\n"
$stdout.write("e", 1, "\n")
STDOUT << "f" << 2 << "\n"
$stdout.printf("%05.1f|%s\n", 3.14159, :sym)
$stdout.putc "g"; $stdout.putc 10
[$stdout.sync, $stdout.fileno, $stdout.tty?, STDOUT.equal?($stdout), $stdout.respond_to?(:flush), $stderr.fileno].then { p _1 }
puts [1, [2, [3]]], nil, :s
print "no newline", "\n"
p
p 1, 2
x = p(:ret); p x
pp({a: 1, b: [1, 2]})
puts "multi\nline"
$, = nil; puts [].inspect
putc "Z"; putc 10
$stdout.flush
display_val = 42.display; puts
