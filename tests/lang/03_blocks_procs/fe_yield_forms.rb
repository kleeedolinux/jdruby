def y0 = yield
def y1 = yield(1)
def y2 = yield(1, 2)
def ya = yield([1, 2])
def yk = yield(1, k: 2)
def ys = yield(*[1, 2, 3])
p y0 { 1 }, y1 { _1 }, y2 { |a| a }, y2 { |a, b| b }, ya { |a| a }, ya { |a, b| b }, ya { |a, | a }
p yk { |a, k:| [a, k] }, ys { |*a| a }, ys { |a, *b| b }, y2 { |*a, b| [a, b] }
p ya { |(a, b)| a + b }, y1 { |a, b = 5| [a, b] }, y2 { |a, b = 5| [a, b] }
def blk_given = block_given?
p blk_given, blk_given {}
def pass_through(&b) = y2(&b)
p pass_through { _1 + _2 }
def explicit(&b) = b.call(10)
p explicit { _1 + 1 }
def yield_in_block = [1, 2].map { |x| yield x }
p yield_in_block { _1 * 3 }
def counter
  i = 0
  yield(i += 1) while i < 3
  i
end
r = []
p counter { r << _1 }, r
def yhash = yield({ a: 1 })
p yhash { |h| h }
def multiple_yield
  yield :a
  yield :b
  :done
end
out = []
p multiple_yield { out << _1 }, out
def nested_yield = y1 { |v| yield v + 1 }
p nested_yield { _1 * 10 }
def yield_ret = (yield; :after)
p yield_ret { next :ignored }
def brk_val = [1, 2, 3].each { |x| return yield(x) if x == 2 }
p brk_val { _1 * 7 }
pr = proc { |a, b| [a, b] }
p pr.call(1), pr.call(1, 2, 3), pr.call([4, 5]), pr.yield(6), pr === 7
l = lambda { |a, b = 2| [a, b] }
p l.call(1), (l.call rescue $!.class)
def to_block(&b) = b
b = to_block { |x| x * 2 }
p [1, 2].map(&b), b.lambda?, to_block(&l).lambda?
def m_with_default_block(&b)
  b ||= proc { :default }
  b.call
end
p m_with_default_block, m_with_default_block { :given }
sum = 0
[1, 2, 3].each { |x; sum| sum = x }
p sum
z = 10
[1].each { |x; z| z = x }
p z
