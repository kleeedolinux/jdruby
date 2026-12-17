Warning[:experimental] = false
STDERR.reopen(File::NULL) # the Ractor threads' reports interleave differently with stdout
$gv = 1
r = Ractor.new { $gv }
begin
  r.join
rescue Ractor::RemoteError => e
  p e.cause.class, e.cause.message
end
r = Ractor.new { $gv2 = 1 }
begin
  r.join
rescue Ractor::RemoteError => e
  p e.cause.class, e.cause.message
end
p Ractor.new { [$stdout.class, $VERBOSE.class, "ab" =~ /b/, $~[0]] }.value
$gv = 5
p $gv
