# Threads can be collected when unreferenced. A caller holding one can still
# join repeatedly and obtain its result, locals or exception after GC.
threads = Array.new(12) do |i|
  Thread.new(i) do |n|
    Thread.current[:index] = n
    token = +"t#{n}"
    [token, -> { token }, binding]
  end
end
threads.each(&:join)
GC.start
p threads.map { |t| t[:index] }
p threads.none? { |t| Thread.list.include?(t) }
p threads.all? { |t| t.join(0).equal?(t) && t.status == false && t.value.equal?(t.value) }
p threads.map { |t| t.value[1].call }
p threads.all? { |t| t.value[2].local_variable_get(:token).equal?(t.value[0]) }

failed = Thread.new do
  Thread.current.report_on_exception = false
  raise ArgumentError, "thread error"
end
Thread.pass until failed.stop?
GC.start
[:value, :join, :value].each do |method|
  failed.public_send(method)
rescue ArgumentError => e
  p [failed.status, e.message]
end

# Returning an escaped proc outlives both its creator's stack and Thread.
def escaped_proc
  Thread.new { value = 17; proc { |n| value += n } }.value
end
callable = escaped_proc
GC.start
p [callable.call(2), callable.call(3)]

# Closing a scheduler and trace events are part of exceptional exits.
class ClosingScheduler
  def initialize(log)
    @log = log
  end
  def block(*) = nil
  def unblock(*) = nil
  def kernel_sleep(*) = nil
  def io_wait(*) = nil
  def fiber_interrupt(*) = nil
  def close
    @log << :close
  end
end
[:ok, :exception, :kill].each do |reason|
  events = []
  hook = TracePoint.new(:thread_begin, :thread_end) { |tp| events << tp.event }
  hook.enable do
    thread = Thread.new do
      Thread.current.report_on_exception = false
      Fiber.set_scheduler(ClosingScheduler.new(events))
      raise ArgumentError, "worker" if reason == :exception
      Thread.exit if reason == :kill
      :returned
    end
    begin
      events << thread.value
    rescue ArgumentError => e
      events << e.message
    end
  end
  p events
end
