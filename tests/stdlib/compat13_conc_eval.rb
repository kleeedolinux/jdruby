# Dynamic lookup from an isolated Proc must not bypass capture checks.
Warning[:experimental] = false
Thread.report_on_exception = false
def evaluate(pr, source)
  pr.call(source)
rescue SyntaxError => e
  [e.class, e.message]
rescue NameError => e
  e.class
end

external = 41
original = proc do |source|
  inner = 20
  eval(source, binding, "isolation.rb", 7)
end
isolated = Ractor.shareable_proc(&original)
prior = Ractor.shareable_proc { external }
reader = proc { external }
def capture(&block)
  Ractor.shareable_proc(&block).call
rescue Ractor::IsolationError => e
  [e.class, e.message]
end
["external", "external = 77", "nested = 19; nested + inner", "missing_value",
 "defined?(external)", "binding.local_variable_defined?(:external)", "yield", "1 +\nexternal.to_i",
 "binding.local_variable_get(:external)", "local_variables", "if false; external; end",
 "[1].map { |external| external + 1 }", "[].map { external }"].each do |src|
  p evaluate(isolated, src)
  p capture(&reader) if src.start_with?("external")
end
p [prior.call, original.call("external"), original.binding.class]
p capture { external }

# A separate local is still available for a read-only capture.
other = 41
read = Ractor.shareable_proc { |src| [other, eval(src, nil, "test.rb", 1)] }
p evaluate(read, "other")
p evaluate(read, "src")
pr = nil.instance_exec { proc { |src| eval(src, nil, "test.rb", 1) } }
p evaluate(pr, "other")
Ractor.make_shareable(pr)
p evaluate(pr, "other")
p Ractor.new { inner = 23; eval("inner") }.value
begin
  Ractor.new { eval("external") }.value
rescue Ractor::RemoteError => e
  p e.cause.class
end

# The compiler marks the original lexical declaration, including repeated
# executions of this method. Existing shareable captures keep their values.
def from_eval(source)
  local = 5
  reader = proc { local }
  before = capture(&reader)
  value = eval(source)
  p [before, value, local, capture(&reader)]
end
from_eval("local")
from_eval("[1].map { |local| local = 2 }")
from_eval("local = 3")
from_eval("local")

def separate_scope
  local = 12
  p capture { local }
end
separate_scope

def first_write
  item = 9 if false
  p capture { item }
  eval("item = 5")
  p capture { item }
  eval("item = 6")
  p capture { item }
end
first_write

def skipped_write
  item = 7
  item = 4 if false
  eval("if false; item = 2; end")
  p capture { item = 3 unless true; item }
  binding.local_variable_set(:item, 11)
  p capture { item }
end
skipped_write

def after_read
  item = 13
  reader = proc { eval("item") }
  p reader.call
  begin
    p Ractor.new(&reader).value
  rescue ArgumentError => e
    p [e.class, e.message]
  rescue Ractor::RemoteError => e
    p e.cause.class
  end
end
after_read

# An isolated Proc can have no outer Env slots. The enclosing method
# still matters for yield. The same binding rules apply through a lambda.
def isolated_yield
  Ractor.shareable_proc { |source| eval(source, nil, "method.rb", 7) }
end
copy = isolated_yield
p evaluate(copy, "yield")
p evaluate(copy, "-> { yield }")
begin
  isolated_yield
rescue ArgumentError => e
  p [e.class, e.message]
end
class EvalYieldScope
  p evaluate(Ractor.shareable_proc { |source| eval(source, nil, "class.rb", 7) }, "yield")
end
p evaluate(proc { |source| eval(source, nil, "top.rb", 7) }, "-> { yield }")
def method_yield
  eval("yield", binding, "method.rb", 7)
end
p method_yield { :forwarded }
def bound_yield
  proc {}.binding
end
p bound_yield { :bound }.eval("yield")
