# Per-feature require lock: a second thread requiring a file that another thread is
# loading blocks (status sleep, require in its backtrace) until the load finishes.
require "tmpdir"
dir = Dir.mktmpdir
path = File.join(dir, "spec7_conc.rb")
File.write(path, <<~RUBY)
  $rec << :pre
  Thread.current[:in] = true
  if t = Thread.current[:wait_for]
    Thread.pass until t.backtrace && t.backtrace.any? { |c| c.include?("require") } && t.stop?
  end
  $rec << :post
RUBY
$rec = []
fin = false
r1 = r2 = nil
t2 = nil
t1 = Thread.new do
  Thread.pass until t2
  Thread.current[:wait_for] = t2
  r1 = require(path)
  Thread.pass until fin
  $rec << :t1_post
end
t2 = Thread.new do
  Thread.pass until t1[:in]
  r2 = require(path)
  $rec << :t2_post
  fin = true
end
t1.join
t2.join
p [r1, r2, $rec]
File.delete(path)
Dir.rmdir(dir)
