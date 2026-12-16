def f(**o) = o.compare_by_identity?
h = {}.compare_by_identity
h[:a] = 1
p f(**h)
def g(k: 0) = k
a = GC.stat(:total_allocated_objects)
100.times { g(**h) }
p GC.stat(:total_allocated_objects) - a
