x = 10
[1].each { x += 1 }
p x
[1].each { y = 5 }
p defined?(y)
a = 1
pr = proc { a }
a = 2
p pr.call
def no_closure = defined?(a) ? :sees : :isolated
p no_closure
blk = nil
1.times { z = 99; blk = -> { z } }
p blk.call
counter = 0
incr = proc { counter += 1 }
5.times(&incr)
p counter
shadow = :outer
[1].each { |shadow| shadow }
p shadow
[1].each { |v; shadow| shadow = :inner }
p shadow
outer = 1
l = lambda do
  inner = 2
  -> { outer + inner }
end
p l.call.call
procs = (1..3).map { |i| proc { i * 100 } }
p procs.map(&:call)
def make_counter
  count = 0
  increment = -> { count += 1 }
  get = -> { count }
  [increment, get]
end
inc, get = make_counter
inc.(); inc.()
inc2, get2 = make_counter
inc2.()
p get.(), get2.()
i = 0
th = []
while i < 3
  j = i
  th << -> { j }
  i += 1
end
p th.map(&:call)
for k in 1..3; end
p k
h = Hash.new { |hash, key| hash[key] = "gen_#{key}" }
p h[:a], h.size
v = 1
define_singleton_method(:sees_v) { v }
v = 2
p sees_v
p binding.local_variable_defined?(:v), binding.local_variables.include?(:x)
