# Ractor isolation distinguishes read-only captures, writes, and implicit yield.
Warning[:experimental] = false
def probe
  yield
rescue ArgumentError, Ractor::IsolationError => e
  p [e.class, e.message]
end
def with_yield
  probe { Ractor.shareable_proc { yield } }
  probe { Ractor.new { yield } }
end

factor = 7
probe { p Ractor.shareable_lambda { |x| factor * x }.call(3) }

count = 0
probe { Ractor.shareable_proc { count += 1 } }
probe { Ractor.shareable_lambda { 2.times { count += 2 } } }
probe { Ractor.new { count = 1 } }
p count

name = :first
name = :second
probe { Ractor.shareable_proc { name } }
with_yield { :outside }

# A shadowing block parameter belongs to its own scope.
value = :outer
reader = Ractor.shareable_lambda { |value| value }
p [reader.call(:inner), value]
