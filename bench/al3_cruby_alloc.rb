# al3: CRuby per-kind / per-site allocation counts over the measured server window
# (variant of bench/yj8_cruby_alloc.rb: every site, keyed file:line, kind like JDRuby's).
# Installed as config/initializers/zz_al3_alloc.rb; active with AL3_ALLOC=<out file>.
if (outf = ENV["AL3_ALLOC"]) && (d = ENV["PERF1_CTL"])
  require "objspace"
  Thread.new do
    f = "#{d}/gcstat.txt"
    n = ->() { File.exist?(f) ? File.readlines(f).size : 0 }
    sleep 0.05 until n.() >= 1
    GC.start; GC.disable
    ObjectSpace.trace_object_allocations_start
    a0 = GC.stat(:total_allocated_objects)
    sleep 0.05 until n.() >= 2
    ObjectSpace.trace_object_allocations_stop
    a1 = GC.stat(:total_allocated_objects)
    $al3_done = [a0, a1]
  end
  at_exit do
    next unless $al3_done
    a0, a1 = $al3_done
    kinds = [String, Array, Hash, Proc, MatchData, Time, Float, Range, Regexp, Exception, Method, UnboundMethod,
             Struct, Enumerator, Thread::Backtrace::Location, Symbol, Integer, Set, Module]
    by_kind = Hash.new(0); kbytes = Hash.new(0); by_site = Hash.new(0); sbytes = Hash.new(0); seen = 0
    ks = Hash.new { |h, k| h[k] = Hash.new(0) }
    ObjectSpace.each_object do |o|
      file = ObjectSpace.allocation_sourcefile(o) or next
      seen += 1
      k = (kinds.find { |c| c === o } || "Object").to_s rescue "Object"
      m = (ObjectSpace.memsize_of(o) rescue 0)
      by_kind[k] += 1; kbytes[k] += m
      s = "#{file}:#{ObjectSpace.allocation_sourceline(o)}"
      by_site[s] += 1; sbytes[s] += m
      ks[k][s] += 1
    end
    File.open(outf, "w") do |io|
      io.puts "window allocated #{a1 - a0} traced_live #{seen} traced_bytes #{kbytes.values.sum}"
      by_kind.sort_by { -_2 }.each { |k, c| io.puts format("K %s %d %d", k, c, kbytes[k]) }
      by_site.sort_by { -_2 }.first(3000).each { |k, c| io.puts format("S %d %d %s", c, sbytes[k], k) }
      ks.each { |k, h| h.sort_by { -_2 }.first(60).each { |s, c| io.puts format("KS %s %d %s", k, c, s) } }
    end
  end
end
