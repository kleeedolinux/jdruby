# Thread.new dispatches #initialize, while .start and .fork go straight to the block.
class CompatThread < Thread
  def initialize(n, plus: 1)
    super(n, plus: plus) { |value, plus:| value + plus }
  end
end

p CompatThread.new(4, plus: 2).value
p CompatThread.start(1) { |n| n }.value
p CompatThread.fork { :forked }.value
[-> { Thread.new }, -> { Thread.start }, -> { Thread.fork },
 -> { Class.new(Thread) { def initialize; end }.new {} }].each do |run|
  run.call
rescue StandardError => e
  p e.class
end

original = Thread.report_on_exception
Thread.report_on_exception = false
t = Thread.new { :done }.join
Thread.report_on_exception = original
p t.report_on_exception, t.native_thread_id
[:initialize, :run, :wakeup].each do |method|
  t.__send__(method) {}
rescue ThreadError => e
  p [method, e.class]
end
t[:fiber_key] = 1
t.thread_variable_set(:thread_key, 2)
t[:fiber_key] = nil
t.thread_variable_set(:thread_key, nil)
p [t.key?(:fiber_key), t.keys.include?(:fiber_key)]
p [t.thread_variable?(:thread_key), t.thread_variables.include?(:thread_key)]
name = +"worker"
t.name = name
name << "-changed"
p [t.name, t.name.frozen?]

# New threads inherit priority and membership even in an enclosed group.
p Thread.new {
  group = ThreadGroup.new
  group.add(Thread.current)
  Thread.current.priority = 1
  group.enclose
  child = Thread.new { [Thread.current.group.equal?(group), Thread.current.priority] }
  result = child.value
  begin
    ThreadGroup::Default.add(Thread.current)
  rescue ThreadError => e
    result << e.message
  end
  group.freeze
  begin
    Thread.new {}.join
  rescue ThreadError => e
    result << e.message
  end
  result
}.value
