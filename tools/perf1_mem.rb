# perf1: memory census after Rails boot (rails runner). Prints RSS, GC.stat, count_objects,
# memsize_of_all per type (if objspace works).
GC.start rescue nil
st = File.read("/proc/self/status")
rss = st[/VmRSS:\s+(\d+)/, 1].to_i / 1024
hwm = st[/VmHWM:\s+(\d+)/, 1].to_i / 1024
puts "rss #{rss} MB hwm #{hwm} MB"
g = GC.stat rescue {}
puts "GC.stat " + g.select { |k, _| %i[count minor_gc_count major_gc_count heap_live_slots heap_allocated_pages total_allocated_objects malloc_increase_bytes oldmalloc_increase_bytes heap_available_slots old_objects].include?(k) }.inspect
co = ObjectSpace.count_objects rescue {}
puts "count_objects " + co.inspect
begin
  require "objspace"
  tot = ObjectSpace.memsize_of_all rescue nil
  puts "memsize_of_all #{tot ? (tot / 1048576.0).round(1) : 'n/a'} MB"
  %w[String Array Hash Object Class Module Proc Regexp Symbol].each do |k|
    c = Object.const_get(k)
    m = ObjectSpace.memsize_of_all(c) rescue nil
    n = 0; ObjectSpace.each_object(c) { n += 1 } rescue (n = "n/a")
    puts "  #{k}: count #{n} memsize #{m ? (m / 1048576.0).round(2) : 'n/a'} MB"
  end
  ct = ObjectSpace.count_objects_size rescue nil
  puts "count_objects_size " + ct.inspect if ct
rescue LoadError => e
  puts "objspace: #{e.message}"
end
puts "loaded_features #{$LOADED_FEATURES.size}"
n = 0; ObjectSpace.each_object(Module) { n += 1 } rescue nil
puts "modules #{n}"
m = 0; ObjectSpace.each_object(Module) { |k| m += k.instance_methods(false).size + k.private_instance_methods(false).size rescue nil } rescue nil
puts "methods (instance, own) #{m}"
