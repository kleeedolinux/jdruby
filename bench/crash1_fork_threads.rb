# crash1: fork-heavy program with threads and allocation (crash campaign scenario fork_threads)
h = {}
ths = 4.times.map { |t| Thread.new { 2000.times { |i| h["#{t}-#{i}"] = [i.to_s * 3, { k: i }] }; :ok } }
20.times do |r|
  pid = Process.fork do
    a = 3.times.map { Thread.new { s = +""; 3000.times { |i| s << i.to_s; [s.dup, /x#{i}/] }; s.size } }
    a.each(&:join)
    GC.start
    exit!(h.size >= 0 ? 0 : 1)
  end
  x = (1..5000).map { |i| "v#{i}" * 2 }
  Process.wait(pid)
  raise "child #{r} failed #{$?.inspect}" unless $?.success?
end
ths.each(&:join)
puts "ok #{h.size}"
