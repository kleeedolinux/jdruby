# Installed by bench/rails/run.sh as config/initializers/zz_perf1_stop.rb (server mode).
# JDRuby does not run puma's INT/TERM traps (the process dies with the default action, so
# JDRUBY_*_STATS exit reports are lost). With PERF1_CTL=<dir> a thread polls that dir:
#   <dir>/snap  -> appends one line "GC.stat ObjectSpace.count_objects" to <dir>/gcstat.txt, removes snap
#   <dir>/stop  -> ends the process through the main thread (SystemExit: at_exit + runtime shutdown)
if (d = ENV["PERF1_CTL"])
  Thread.new do
    loop do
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
