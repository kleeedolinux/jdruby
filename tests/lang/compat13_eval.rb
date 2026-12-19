class C13Eval
  ANSWER = :caller
  def lookup(receiver)
    receiver.instance_eval("ANSWER")
  end
  def eval_inside_method(value)
    eval("return value * 2")
    :miss
  end
  def via_alias
    alias c13_alternate_eval eval
    value = 4
    c13_alternate_eval("value += 8")
    value
  end
  def via_singleton(receiver)
    class << receiver
      return :inner
    end
    :outer
  end
  def with_block
    eval("1.times { yield }")
  end
  def from_rescue
    raise "failure"
  rescue RuntimeError
    [1].each { return :done }
  end
  def backtrace_line
    raise "failure"
  ensure
    return caller(0, 1).first.split(":")[-3].to_i - __LINE__
  end
end
class C13Receiver
  ANSWER = :receiver
end
o = C13Eval.new
p [o.lookup(C13Receiver.new), o.eval_inside_method(3), o.via_alias]
p [o.via_singleton(Object.new), o.from_rescue, $!, o.backtrace_line]
values = []
o.with_block { values << :ok }
p values
begin
  Object.new.instance_eval("\n\nraise\n", "negative.rb", -14)
rescue RuntimeError => e
  p [e.backtrace.first.split(":")[0, 2], e.backtrace_locations.first.lineno]
end
begin
  eval("if true", TOPLEVEL_BINDING, "oops.rb", -100)
rescue SyntaxError => e
  p e.message.split(":")[0, 2]
end
class C13EvalParent
  def forwarded(x, *rest, extra:, **kwargs, &handler)
    [x, rest, extra, kwargs, handler.call]
  end
end
class C13EvalChild < C13EvalParent
  def forwarded(x, *rest, extra:, **kwargs, &handler)
    x += 1
    eval("super")
  end
end
p C13EvalChild.new.forwarded(1, 2, 3, extra: 4, last: 5) { :block }
p -> { Proc.new { eval("return :inside") }.call; :after }.call
p (Proc.new { eval("return :outer") }.call rescue $!.class)
begin
  eval("1.times { yield }")
rescue SyntaxError, LocalJumpError => e
  p e.class
end
