# eval with an explicit Binding: reads/writes the binding's locals, defines
# new locals visible to later evals on the same binding.
def make
  x = 10
  y = 20
  binding
end
b = make
p eval("x + y", b)
eval("x = 5", b)
p eval("x * 2", b)
eval("z = x + 1", b)
p eval("z", b)
p b.local_variable_get(:x)

def counter
  n = 0
  inc = -> { n += 1 }
  [binding, inc]
end
bb, inc = counter
inc.call
inc.call
p eval("n", bb)
eval("n += 100", bb)
inc.call
p eval("n", bb)

v = 3
p eval("v + 1", binding)
p binding.eval("[v, defined?(v)]")
