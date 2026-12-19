# --backtrace-limit only affects display, in the requested frame order.
require "rbconfig"
script = <<~'RUBY'
  e = RuntimeError.new("example")
  e.set_backtrace(%w[first second third fourth fifth])
  p [Thread::Backtrace.limit, e.backtrace.size]
  print e.full_message(highlight: false)
  print e.full_message(highlight: false, order: :bottom)
RUBY
[["--backtrace-limit=0"], ["--backtrace-limit", "2"], ["--backtrace-limit=3"], ["--backtrace-limit=-1"]].each do |args|
  print IO.popen([RbConfig.ruby, *args, "-e", script], &:read)
end
