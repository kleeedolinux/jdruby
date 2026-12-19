# A hook enabled dynamically, after the caller and its target methods
# have already executed. Both the current frame and future calls matter.
def c13_active(trace, n)
  trace.enable
  local = n + 1
  trace.disable
  local * 2
end

def c13_leaf(n)
  n * 3
end

def c13_caller(trace)
  trace.enable
  c13_leaf(4)
ensure
  trace.disable
end

p c13_leaf(1)
calls = []
probe = TracePoint.new(:call, :return) do |tp|
  next unless tp.method_id == :c13_leaf
  calls << [tp.event, tp.binding.local_variable_get(:n)]
end
p c13_caller(probe)
p calls
p c13_leaf(2)
p calls

seen = []
saved = nil
change = TracePoint.new(:line) do |tp|
  next unless tp.method_id == :c13_active && tp.path == __FILE__
  b = tp.binding
  seen << [b.local_variable_get(:n), b.local_variable_get(:local)]
  if saved.nil?
    saved = b
    b.local_variable_set(:n, 7)
  end
end
p c13_active(change, 3)
p seen
p saved.local_variable_get(:local)

# Repeated eval of a path is a distinct compilation, even if the callable
# is defined on the same source line.
first = eval("->(x) { x * 2 }", binding, "generated.rb", 20)
second = eval("->(x) { x * 3 }", binding, "generated.rb", 20)
lines = []
events = TracePoint.new(:line) { |tp| lines << tp.lineno if tp.path == "generated.rb" }
p events.enable { [first.call(2), second.call(2), first.call(3)] }
p lines

def c13_regexp
  /#{1}/o
end
before = c13_regexp
hits = []
tracker = TracePoint.new(:call) { |tp| hits << tp.method_id if tp.method_id == :c13_regexp }
p tracker.enable { before.equal?(c13_regexp) }
p hits

# The call predates enable. Even an exception raised in the method body
# produces a single return event, and remains pending after the callback.
def c13_unwind(hook, fail_now)
  hook.enable
  value = 10
  raise "stop" if fail_now
  value + 1
end
[false, true].each do |fail_now|
  marks = []
  hook = TracePoint.new(:return) do |tp|
    next unless tp.method_id == :c13_unwind
    marks << [tp.return_value, tp.binding.local_variable_get(:value), tp.lineno]
  end
  begin
    result = c13_unwind(hook, fail_now)
  rescue RuntimeError => e
    result = e.message
  ensure
    hook.disable
  end
  p [result, marks]
end

# The same lexical body can run under the JIT or the interpreter. A
# later isolation attempt must see captures from both execution paths.
Warning[:experimental] = false
def c13_eval_capture
  proc { eval("yield") }
end
observer = TracePoint.new(:line) {}
before = c13_eval_capture
begin
  observer.enable { before.call }
rescue LocalJumpError => e
  p e.class
end
after = observer.enable { c13_eval_capture }
[before, after, c13_eval_capture].each do |pr|
  begin
    p Ractor.shareable_proc(&pr).class
  rescue ArgumentError => e
    p [e.class, e.message]
  end
end
