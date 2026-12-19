def c13_collect(n, scale = 2)
  result = n * scale
  result + 1
end
snapshots = []
probe = TracePoint.new(:call, :return) do |event|
  next unless event.method_id == :c13_collect
  b = event.binding
  b.local_variable_set(:n, 6) if event.event == :call
  snapshots << [event.event, b.local_variables, b.local_variable_get(:n), b.local_variable_get(:result)]
end
p probe.enable { c13_collect(5) }
p snapshots
saved = []
events = []
watch = TracePoint.new(:call, :line, :return) do |tp|
  next unless tp.method_id == :c13_collect
  b = tp.binding
  saved << b
  events << [tp.event, b.local_variable_get(:scale), b.local_variable_get(:result)]
end
p watch.enable { c13_collect(7) }
p [events, saved.map { |b| b.local_variable_get(:result) }]
entry = nil
watch = TracePoint.new(:call) { |tp| entry = tp.binding if tp.method_id == :c13_collect }
watch.enable { c13_collect(11, 3) }
p entry.local_variable_get(:result)
scripts = []
source = "1 + 2"
compiled = TracePoint.new(:script_compiled) { |ev| scripts << [ev.event, ev.eval_script] }
p compiled.enable { eval(source) }
p scripts
