def a = raise(ArgumentError, "uncaught here")
puts "before"
$stdout.flush
at_exit { puts "exiting" }
a
puts "never"
