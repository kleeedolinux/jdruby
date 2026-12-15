=begin
this is a block comment
p :not_run
=end
p DATA.read
DATA.rewind rescue nil
p __method__
p [__LINE__,
   __LINE__]
=begin extra
=end
puts "done"
__END__
line one
line two
