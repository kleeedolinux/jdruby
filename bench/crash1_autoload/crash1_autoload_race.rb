# crash1: two threads hit an autoload constant at once; CRuby makes the
# second wait until the first finished loading the file.
autoload :Crash1Slow, File.join(__dir__, "crash1_slow.rb")
r = 4.times.map { Thread.new { begin; Crash1Slow.create; rescue Exception => e; e.class.name + ": " + e.message; end } }.map(&:value)
p r
