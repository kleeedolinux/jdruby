# Kernel#print / IO#print honour $\ (output record separator) and print $_ without
# arguments (cg25: `ruby -l` sets $\)
$stdout.sync = true
$\ = "X"
print 1
$stdout.print 2
$_ = "u"
print
$stdout.print
$\ = nil
print "a", "b"
puts
$\ = "\n"
print "line"
$\ = nil
