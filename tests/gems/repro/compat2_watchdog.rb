# compat2 debugging aid: -r this file; after WD seconds (default 6) print every thread's
# backtrace to stderr (finds where a green-thread program waits forever).
Thread.new do
  sleep((ENV["WD"] || 6).to_f)
  Thread.list.each do |t|
    $stderr.puts "== #{t.inspect}"
    $stderr.puts((t.backtrace || []).first(25))
  end
  $stderr.flush
end
