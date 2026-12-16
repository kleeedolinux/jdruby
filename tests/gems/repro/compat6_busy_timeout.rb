require "timeout"
$stdout.sync = true
x = 0
case ENV["M"]
when "while"
  begin; Timeout.timeout(0.2) { while true; x += 1; end }; rescue Timeout::Error; p :while_ok; end
when "loop"
  begin; Timeout.timeout(0.2) { loop { x += 1 } }; rescue Timeout::Error; p :loop_ok; end
when "times"
  begin; Timeout.timeout(0.2) { 1_000_000_000.times { x += 1 } }; rescue Timeout::Error; p :times_ok; end
when "thr"
  t = Thread.new { begin; Timeout.timeout(0.2) { loop { x += 1 } }; rescue Timeout::Error; :thr_ok; end }
  p t.value
end
