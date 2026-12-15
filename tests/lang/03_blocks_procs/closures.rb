def counter
  n = 0
  inc = -> { n += 1 }
  get = -> { n }
  [inc, get]
end
inc, get = counter
3.times { inc.call }
p get.call
adders = (1..3).map { |i| ->(x) { x + i } }
p adders.map { |f| f.(10) }
x = 1
[1].each { x += 1; y = 5 }
p x, defined?(y)
blk = proc { |a, b = 2, *c| [a, b, c] }
p blk.call(1), blk.call(1, 2, 3, 4), blk.call([9, 8, 7]), blk.(), blk[5]
p proc { |a| a }.call(1, 2), proc { |a, | a }.call([1, 2]), lambda { |a| a }.call([1, 2])
def yielder
  yield 1, 2
end
yielder { |a| p a }
yielder { |a, b, c| p [a, b, c] }
yielder { |*a| p a }
def pass_through(&b) = b
pr = pass_through { |v| v * 2 }
p pr.call(4), pr.lambda?, pr.arity, lambda { |a, b| }.arity, proc { |*a| }.arity
p [1, 2, 3].map(&:to_s), %w[a b].each_with_index.to_a, [[1, 2], [3, 4]].map { |a, b| a + b }
compose = method(:p) >> ->(v) { v }
sq = ->(v) { v * v }
add1 = ->(v) { v + 1 }
p (sq >> add1).(3), (sq << add1).(3), sq.curry.(4), ->(a, b) { a + b }.curry[1][2]
def block_given_test = block_given?
p block_given_test, block_given_test {}
z = 10
l = ->(z) { z * 2 }
p l.(3), z
p [1, 2, 3].each_slice(2).map { it.sum }, [3, 1].sort_by { -_1 }
gen = Enumerator.new { |yy| yy << 1; yy << 2; yy.yield 3 }
p gen.to_a, gen.next, gen.take(2)
