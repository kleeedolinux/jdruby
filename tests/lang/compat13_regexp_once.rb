# A second thread reaches the same literal while the first interpolation
# is suspended. It must not run its own interpolation, even across a GC.
gate = Queue.new
ready = Queue.new
calls = []
once = proc { |s, init| /#{calls << s; init.call; s}/o }
first = Thread.new { once.call("foo", proc { ready << true; gate.pop }) }
ready.pop
second = Thread.new { ready << true; once.call("bar", proc {}) }
ready.pop
Thread.pass
GC.start
gate << true
p [first.value.source, first.value.equal?(second.value), calls]
first = second = nil
GC.start
p [once.call.source, calls]

# An exception in the owner allows a waiter to take over.
work = proc { |init| /#{init.call}/o }
owner = Thread.new do
  work.call(proc { ready << true; gate.pop; raise "failed" })
rescue RuntimeError => e
  e.message
end
ready.pop
waiter = Thread.new { ready << true; work.call(proc { "retried" }) }
ready.pop
Thread.pass
gate << true
p [owner.value, waiter.value.source, waiter.value.equal?(work.call)]

# Unwinding a waiting thread cannot clear the active owner's reservation.
waiting = proc { |s, init| /#{init.call; s}/o }
owner = Thread.new { waiting.call("ok", proc { ready << true; gate.pop }) }
ready.pop
waiter = Thread.new { ready << true; waiting.call("lost", proc {}) }
ready.pop
Thread.pass
waiter.kill.join
gate << true
p [waiter.value, owner.value, waiting.call]

# Recursive calls on one thread may interpolate, but only the outer
# call can publish a result. The same rule applies between fibers.
seen = []
recursive = proc { |x| /#{seen << x; x == 1 ? recursive.call(2).source + "o" : "inner"}/o }
result = recursive.call(1)
p [result.source, result.equal?(recursive.call(3)), seen, result.frozen?]
fiber_once = proc { |x| /#{Fiber.yield if x == 1; x}/o }
fiber = Fiber.new { fiber_once.call(1) }
fiber.resume
p [fiber_once.call(2), fiber.resume, fiber_once.call(3)]

# An exception after recursive interpolation, an invalid regexp, and
# a non-local return all leave their sites available for a retry.
recover = proc { |x| /#{if x == :outer; recover.call(:inner); raise "outer"; end; x}/o }
p [(recover.call(:outer) rescue $!.message), recover.call(:next), recover.call(:later)]
compile = proc { |x| /#{x}/o }
p [(compile.call("[") rescue $!.class), compile.call("ok"), compile.call("unused")]
def c13_exit_once(x)
  /#{return :early if x; "late"}/o
end
p [c13_exit_once(true), c13_exit_once(false), c13_exit_once(true)]

# Equal source positions in separately evaluated code are distinct sites.
code = 'proc { |x| /#{x}/o }'
a = eval(code, binding, "same.rb", 1)
b = eval(code, binding, "same.rb", 1)
p [a.call(1), b.call(2), a.call(3)]

# Both direct loop exits and throws through nested blocks must release
# ownership before the next thread or call reaches this site.
p [1, 2, 3].map { |x| /#{next :early if x == 1; x}/o }
def c13_once_block_exit(x)
  /#{[x].each { |v| return :stopped if v }; "ok"}/o
end
p [c13_once_block_exit(true), c13_once_block_exit(false), c13_once_block_exit(true)]
escape = proc { |x| /#{throw :done if x == :a; x}/o }
p [catch(:done) { escape.call(:a) }, escape.call(:b), escape.call(:c)]

# Killing the thread that is evaluating an interpolation unwinds it.
abort_once = proc { |init| /#{init.call}/o }
worker = Thread.new { abort_once.call(proc { ready << true; gate.pop }) }
ready.pop
worker.kill.join
p [abort_once.call(proc { "after" }), abort_once.call]

begin
  eval('n = 0; begin; n += 1; raise; rescue; /#{retry if n == 1; n}/o; end')
rescue SyntaxError => e
  p [e.class, e.message.include?("Invalid retry")]
end

# A literal does not dispatch through an overridable constructor.
class << Regexp
  alias c13_original_new new
  def new(*)
    raise "overridden"
  end
end
begin
  literal = proc { |x| /#{x}/o }
  p [literal.call("a"), literal.call("b"), /static/]
ensure
  class << Regexp
    alias new c13_original_new
    remove_method :c13_original_new
  end
end
