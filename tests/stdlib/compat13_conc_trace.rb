Warning[:experimental] = false
lines = []
start = __LINE__
TracePoint.new(:line) { |tp| lines << tp.lineno - start if tp.path == __FILE__ }.enable do
  Ractor.new {
    x = 1
    x + 1
  }.value
  [1].map {
    2
  }.first
  [3]
    .last
  z = 1
end
p lines

class Object
  def check_line
    caller_locations(1, 1).first.lineno
  end
end
first = __LINE__
point = Object.new.then do |obj|
  obj
end.check_line
p point - first

# An unrestricted TracePoint sees other threads in its own Ractor.
class TraceEvent
  def self.travel
    :visited
  end
end
seen = []
observer = TracePoint.new(:call) do |event|
  seen << Ractor.main? if event.method_id == :travel && event.self.equal?(TraceEvent)
end
observer.enable
begin
  TraceEvent.travel
  p Ractor.new {
    local = []
    TracePoint.new(:call) do |event|
      local << Ractor.main? if event.method_id == :travel && event.self.equal?(TraceEvent)
    end.enable
    GC.start
    TraceEvent.travel
    local
  }.value
  Thread.new { TraceEvent.travel }.join
ensure
  observer.disable
end
p seen

# A hook that has yielded its stack must not suppress events on another.
log = []
worker = Fiber.new { TraceEvent.travel }
other = TracePoint.new(:call) do |event|
  next unless event.method_id == :travel
  if Fiber.current.equal?(worker)
    log << :suspend
    Fiber.yield
    log << [event.method_id, event.binding.receiver.equal?(TraceEvent)]
  else
    log << :resumed_main
  end
end
other.enable
begin
  worker.resume
  TraceEvent.travel
  worker.resume
ensure
  other.disable
end
p log
