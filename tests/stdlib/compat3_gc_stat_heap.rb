# GC.stat / GC.stat_heap / GC.latest_gc_info expose CRuby 4.0's keys
p GC.stat.keys.include?(:heap_live_slots), GC.stat(:count).is_a?(Integer)
p GC.stat_heap.keys, GC.stat_heap(0).keys
p GC.stat_heap.map { |i, h| [i, h[:slot_size]] }, GC.stat_heap(2, :slot_size)
p((GC.stat_heap(9) rescue $!.class))
p GC.latest_gc_info.keys.include?(:major_by)
