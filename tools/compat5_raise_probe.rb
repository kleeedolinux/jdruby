# compat5: print where every ThreadError is raised (thread, caller) for leak hunting
TracePoint.new(:raise) do |tp|
  e = tp.raised_exception
  if e.is_a?(ThreadError)
    warn "RAISE-PROBE #{Thread.current.inspect} id=#{e.object_id} main=#{Thread.current == Thread.main}\n  " + caller(1, 25).join("\n  ")
  end
end.enable
