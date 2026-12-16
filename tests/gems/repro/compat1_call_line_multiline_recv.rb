# The frame of a call whose receiver spans several lines is reported at the line of the
# message (".call" / ".map" / "end.call"), not at the receiver's first line (CRuby: 8, 13, 20; jdruby 5, 11, 18;
# ActiveSupport backtrace_cleaner_test 8 F)
def m1
  -> do
    caller_locations(1, 1)[0].lineno
  end
    .call
end
def m2
  [1,
   2]
    .map { caller_locations(2, 1)[0].lineno }
    .first
end
def m3
  x = 1
  -> do
    raise "x"
  end.call rescue $!.backtrace_locations[1].lineno
end
p m1
p m2
p m3
