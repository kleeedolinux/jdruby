# repro (std11; activesupport IsolatedExecutionState/CurrentAttributes/thread_mattr_accessor
# with isolation_level = :fiber, 3 failures): Enumerator#next runs its block in its own
# fiber, so Fiber.current (and its instance variables / fiber-local storage) differ there.
# CRuby prints [false, nil, nil]
Fiber.attr_accessor :st
Fiber.current.st = 42
Thread.current[:x] = 1
outer = Fiber.current
e = Enumerator.new { |y| y << [Fiber.current.equal?(outer), Fiber.current.st, Thread.current[:x]] }
p e.next
