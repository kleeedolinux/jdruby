# `ruby -Ia:b` adds both directories (one -I value is a PATH_SEPARATOR list), in order,
# before later -I values (rspec-support shell_out: "-I#{$LOAD_PATH.join(':')}").
require "rbconfig"
require "tmpdir"
Dir.mktmpdir("c6inc") do |d|
  d = File.realpath(d)
  a, b, c = %w[a b c].map { |x| File.join(d, x).tap { |p| Dir.mkdir(p) } }
  File.write(File.join(b, "c6inc_lib.rb"), "puts :from_b\n")
  code = 'p $LOAD_PATH.take(3).map { |x| File.basename(x) }; require "c6inc_lib"'
  puts IO.popen([RbConfig.ruby, "-I#{a}:#{b}", "-I#{c}", "-e", code], err: [:child, :out], &:read)
  puts IO.popen([RbConfig.ruby, "-I", "#{a}:#{b}", "-e", code.sub("take(3)", "take(2)")], err: [:child, :out], &:read)
end
