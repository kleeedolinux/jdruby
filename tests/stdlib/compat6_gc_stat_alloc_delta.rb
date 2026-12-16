# GC.stat(:total_allocated_objects) itself allocates nothing, and code that allocates
# nothing shows a delta of 0 (sqlite3 test_step_does_not_allocate_when_done).
def noop = nil
def measure
  2.times.map do
    yield
    b = GC.stat(:total_allocated_objects)
    yield
    GC.stat(:total_allocated_objects) - b
  end.last
end
p measure { }
p measure { noop }
p measure { 1 + 2 }
p measure { :sym.to_proc }
p measure { GC.count }
p(measure { "x" + "y" } > 0)
p(measure { Object.new } >= 1)
h = {}
p measure { h[:a] }
p GC.stat[:total_allocated_objects].is_a?(Integer)
p :upcase.to_proc.equal?(:upcase.to_proc)
p %w[a b].map(&:upcase)
p :upcase.to_proc.lambda?
