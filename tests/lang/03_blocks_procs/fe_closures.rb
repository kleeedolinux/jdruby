def counter
  c = 0
  [-> { c += 1 }, -> { c }]
end
inc, get = counter
3.times { inc.() }
p get.()
x = 10
add = proc { |y| x + y }
x = 20
p add.(1)
ps = []
3.times { |i| ps << -> { i * 10 } }
p ps.map(&:call)
for j in 1..3
  ps << -> { j }
end
p ps.last(3).map(&:call)
def yielder = yield(1, 2)
p yielder { |a, b| a + b }
p yielder(&->(a, b) { a * b })
m = 5.method(:+)
p m.call(3), [1, 2].map(&5.method(:*)), m.to_proc.(1), m.unbind.bind(7).call(1)
sq = proc { |v| v * v }
dbl = proc { |v| v * 2 }
p (sq >> dbl).(3), (sq << dbl).(3), sq.curry, ->(a, b, c) { a + b + c }.curry[1][2][3]
p :upcase.to_proc.("a"), %w[a b].map(&:upcase)
z = 1
blk = proc { z += 1 }
blk.call; blk.call
p z
def takes(&b) = b
pr = takes { |q| q }
p pr.class, pr.lambda?, pr.call(1, 2), pr.parameters, ->(a, b = 1, *c, d:, &e) {}.parameters
def make_lambda = lambda { |a| return a * 2; 0 }
p make_lambda.(4)
def proc_ret
  pr = Proc.new { return :from_proc }
  pr.call
  :after
end
p proc_ret
gen = Enumerator.new do |y|
  y << 1
  y << 2
  y.yield 3
end
p gen.to_a, gen.map { _1 + 1 }, gen.first(2), gen.lazy.map { _1 * 2 }.to_a
fib = Enumerator.new { |y| a, b = 0, 1; loop { y << a; a, b = b, a + b } }
p fib.take(10), fib.lazy.select(&:even?).first(4)
b2 = binding
w = 3
p b2.local_variable_get(:w), b2.local_variable_defined?(:w)
def bl(&b) = b.arity
p bl { |a| }, bl { |*a| }, bl { }, bl { |a, b| }, proc { || }.arity
v = [1, 2, 3].each_with_object({}) { |i, h| h[i] = i * i }
p v
p (1..3).each_cons(2).to_a, [3, 1, 2].sort_by { -_1 }, [1, 2, 3, 4].partition(&:even?)
p [1, 2].zip([3, 4]).map { |a, b| a * b }, [[1, [2]]].map { |a, (b)| [a, b] }
