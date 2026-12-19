require "stringio"

prof = GC::Profiler
was_disabled = GC.disable
measure = GC.measure_total_time
begin
  GC.start
  prof.disable
  prof.clear
  p [prof.enabled?, prof.raw_data, prof.result, prof.total_time]
  p [prof.enable, prof.raw_data, prof.result]
  GC.measure_total_time = false
  ns = GC.total_time
  count = GC.count
  GC.start
  p [GC.count == count + 1, ns == GC.total_time, GC.measure_total_time]
  p [GC.verify_internal_consistency, count + 1 == GC.count]
  row = prof.raw_data.fetch(0)
  p row.keys.sort
  p row[:GC_FLAGS].keys.sort
  p [row[:GC_TIME].positive?, row[:GC_INVOKE_TIME] >= 0.0, row[:GC_IS_MARKED],
     row[:HEAP_TOTAL_SIZE] >= row[:HEAP_USE_SIZE], row[:HEAP_TOTAL_OBJECTS].positive?,
     row[:MOVED_OBJECTS] >= 0, (row[:GC_TIME] - prof.total_time).abs < 0.000001]
  info = {other: 1}
  p [GC.latest_gc_info(info).equal?(info), info[:other], GC.latest_gc_info(nil).keys.sort]
  p [info[:gc_by], info[:immediate_sweep], info[:state], GC.latest_gc_info(:major_by) != nil,
     info[:weak_references_count] >= info[:retained_weak_references_count]]
  [1, :bad_key].each do |k|
    begin
      GC.latest_gc_info(k)
    rescue => e
      p e.class
    end
  end
  GC.measure_total_time = true
  GC.start(full_mark: false)
  p [GC.total_time > ns, prof.raw_data.size, prof.total_time.positive?]
  io = StringIO.new
  p [prof.report(io), io.string == prof.result, io.string.include?("GC Time(ms)")]
  prof.disable
  p [prof.enabled?, prof.raw_data, prof.result, prof.total_time]
  prof.enable
  p prof.raw_data.length
  p [prof.clear, prof.raw_data, prof.total_time]
ensure
  prof.disable
  prof.clear
  GC.measure_total_time = measure
  GC.enable unless was_disabled
end
