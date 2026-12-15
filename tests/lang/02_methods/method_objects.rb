def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { def add(a, b = 2, *r, k: 1, **o, &blk) = a + b }
t { [method(:add).arity, method(:add).name, method(:add).owner, method(:puts).arity, 1.method(:+).arity, [].method(:push).arity] }
t { m = 5.method(:+); [m.call(3), m.(4), m[5], m.to_proc.(1), [1, 2].map(&5.method(:*)), m.receiver, m.unbind.bind(7).call(1)] }
t { um = Array.instance_method(:size); [um.class, um.name, um.bind_call([1, 2]), um.owner] }
t { def opt(a, b = a * 2) = [a, b] }
t { [opt(1), opt(1, 5), method(:opt).arity, proc { |x, y| }.arity, lambda { |x, y| }.arity, proc { |*x| }.arity, proc { || }.arity, proc { }.arity] }
t { [->(x) { x * 2 }.call(4), ->(x, y = 1) { x + y }.(1), proc { |a, b| [a, b] }.call([1, 2]), lambda { |a, b| [a, b] }.call(1, 2), proc { |a| a }.call(1, 2)] }
t { ->(x) { x }.call(1, 2) }
t { [proc { 1 }.lambda?, lambda { }.lambda?, method(:add).to_proc.lambda?, proc { |x| x }.curry.class, ->(a, b, c) { a + b + c }.curry[1][2][3], ->(a, b) { a * b }.curry.(2).(5)] }
t { sq = ->(x) { x * x }; inc = ->(x) { x + 1 }; [(sq >> inc).(3), (sq << inc).(3), [1, 2].map(&sq), (method(:opt) >> ->(a) { a.sum }).(1)] }
t { [respond_to?(:add, true), self.class, __method__.inspect, defined?(add), defined?(zork), method(:add).source_location.class] }
t { def kw(a:, b: 2) = [a, b] }
t { [kw(a: 1), kw(b: 3, a: 1), kw(**{a: 5})] }
t { kw }
t { kw(a: 1, c: 2) }
t { def splat(*a, **k) = [a, k] }
t { [splat(1, 2), splat(x: 1), splat(1, {x: 1}), splat(*[1, 2], **{y: 2}), splat({x: 1})] }
