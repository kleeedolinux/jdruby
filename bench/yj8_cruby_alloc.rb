# yj8: CRuby per-class / per-site allocation counts over the measured server window.
# Installed as config/initializers/zz_yj8_alloc.rb in a CRuby app copy; active with
# YJ8_ALLOC=<out file>. Window = between the 1st and 2nd line of $PERF1_CTL/gcstat.txt
# (bench/rails/run.sh snaps). GC is disabled in the window so every allocation survives
# until it is counted (ObjectSpace allocation tracing).
if (outf = ENV["YJ8_ALLOC"]) && (d = ENV["PERF1_CTL"])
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
    $yj8_done = [a0, a1]
  end
  at_exit do
    next unless $yj8_done
    a0, a1 = $yj8_done
    by_class = Hash.new(0); by_site = Hash.new(0); bytes = Hash.new(0); seen = 0
    ObjectSpace.each_object do |o|
      file = ObjectSpace.allocation_sourcefile(o) or next
      seen += 1
      k = (o.class rescue BasicObject).to_s rescue "?"
      by_class[k] += 1
      bytes[k] += (ObjectSpace.memsize_of(o) rescue 0)
      by_site["#{file}:#{ObjectSpace.allocation_sourceline(o)} #{ObjectSpace.allocation_class_path(o)}##{ObjectSpace.allocation_method_id(o)}"] += 1
    end
    File.open(outf, "w") do |io|
      io.puts "window allocated #{a1 - a0} traced_live #{seen} traced_bytes #{bytes.values.sum}"
      by_class.sort_by { -_2 }.first(25).each { |k, c| io.puts format("  %-28s %9d %11d", k, c, bytes[k]) }
      io.puts "sites:"
      by_site.sort_by { -_2 }.first(40).each { |k, c| io.puts format("  %9d %s", c, k) }
    end
  end
end
