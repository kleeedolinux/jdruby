# rt25: copy of perf1_stop.rb (installed by rt25_run.sh as
# config/initializers/zz_perf1_stop.rb) plus <dir>/gc -> GC.start (full) then
# removes the file, so a snapshot can show what a full collection frees.
if (d = ENV["PERF1_CTL"])
  Thread.new do
    loop do
      if File.exist?("#{d}/gc")
        GC.start
        GC.start
        File.delete("#{d}/gc")
      end
      if File.exist?("#{d}/snap")
        s = (GC.stat rescue {}); o = (ObjectSpace.count_objects rescue {})
        File.open("#{d}/gcstat.txt", "a") { |io| io.puts({ t: Time.now.to_f, gc: s, objs: o }.inspect) }
        File.delete("#{d}/snap")
      end
      break if File.exist?("#{d}/stop")
      sleep 0.1
    end
    Thread.main.raise(SystemExit.new(0))
  end
end
