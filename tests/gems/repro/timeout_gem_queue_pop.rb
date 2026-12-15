# timeout gem 0.6.1: Timeout.timeout(0.5) { Queue.new.pop } must raise Timeout::Error
# (CRuby 4.0.9 does); jdruby raised "No live threads left. Deadlock?" (std7).
# Needs GEM_HOME with timeout-0.6.1. JD_TRACE=1 logs the blocking calls.
gem "timeout", "0.6.1"
require "timeout"
if ENV["JD_TRACE"]
  module LogPop
    def pop(*a, **k) = ($stderr.puts("pop> #{Thread.current.name.inspect}"); r = super; $stderr.puts("pop< #{Thread.current.name.inspect}"); r)
  end
  Thread::Queue.prepend(LogPop)
  module LogWait
    def wait(m, t = nil) = ($stderr.puts("wait> #{t.inspect}"); r = super; $stderr.puts("wait<"); r)
  end
  Thread::ConditionVariable.prepend(LogWait)
end
begin
  Timeout.timeout(0.5) { Queue.new.pop }
  puts "no error"
rescue Timeout::Error => e
  puts "ok #{e.class}"
end
