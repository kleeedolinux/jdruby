# Eval can create escaping blocks with and without an environment of its own.
Warning[:experimental] = false

def captured_eval
  outer = :ok
  other = 12
  scope = binding
  p eval("Ractor.shareable_proc { outer }.call", scope)
  p scope.eval("inner = :yes; Ractor.shareable_proc { [outer, inner] }.call")
  p eval("nested = 123; eval('Ractor.shareable_lambda { [nested, inner, outer] }.call')", scope)
  p eval("proc { outer }.binding.local_variable_get(:outer)", scope)
  reader = scope.eval("proc { [other, outer] }")
  scope.eval("later = :hidden")
  reader
end

reader = captured_eval
GC.start
p [reader.binding.eval("other"), reader.binding.local_variable_defined?(:later)]
isolated = Ractor.shareable_proc(&reader)
GC.start
p isolated.call

# The same location can be compiled against bindings with different layouts.
def left_scope
  left = :first
  binding
end
def right_scope
  right = :second
  binding
end
left = eval("proc { binding }", left_scope, "same.rb", 5)
right = eval("proc { binding }", right_scope, "same.rb", 5)
GC.start
p [left.call.local_variable_get(:left), right.call.local_variable_get(:right)]

# Escaping binding and Proc share the original slot after the method exits.
def saved_bindings
  item = Object.new
  eval("[proc { item }, binding]")
end
get, saved = saved_bindings
GC.start
p get.call.equal?(saved.local_variable_get(:item))
saved.local_variable_set(:item, :changed)
p get.call

# Capturing names must not expose objects to isolated code.
def isolated_eval
  secret = []
  scope = binding
  begin
    scope.eval("Ractor.shareable_proc { secret }")
  rescue Ractor::IsolationError => e
    p e.class
  end
  test = scope.eval("Ractor.shareable_proc { |src| eval(src) }")
  GC.start
  p test.call("binding.local_variable_defined?(:secret)")
  begin
    test.call("secret")
  rescue SyntaxError => e
    p e.class
  end
  begin
    scope.eval("Ractor.shareable_proc { secret = 1 }")
  rescue ArgumentError => e
    p e.class
  end
end
isolated_eval

# Assignment history belongs to the declaring scope. A dead declaration
# followed by one eval assignment is still eligible for sharing.
def share_in(source, scope)
  eval(source, scope)
rescue Ractor::IsolationError => e
  [e.class, e.message]
end
def assignment_history
  repeated = :a
  repeated = :b
  unassigned = nil if false
  side = :c
  scope = binding
  p share_in("Ractor.shareable_proc { repeated }.call", scope)
  p share_in("unassigned = 5; Ractor.shareable_proc { unassigned }.call", scope)
  p share_in("side = :d; Ractor.shareable_proc { side }.call", scope)
  p share_in("sub = 1; sub = 2; eval('Ractor.shareable_proc { sub }.call')", scope)
  p share_in("value = 7; eval('Ractor.shareable_proc { value }.call')", scope)
end
assignment_history
