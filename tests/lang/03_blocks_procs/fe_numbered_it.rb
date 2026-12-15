p [1, 2, 3].map { it * 2 }
p [1, 2, 3].map { _1 * 3 }
p [[1, 2], [3, 4]].map { _1 + _2 }
p [[1, 2], [3, 4]].map { _1 }
p [[1, 2], [3, 4]].map { it }
p [3, 1, 2].sort { _2 <=> _1 }
p({ a: 1, b: 2 }.map { "#{_1}=#{_2}" })
p({ a: 1 }.map { it })
pr = proc { it }
p pr.call(5), pr.arity, pr.parameters
pn = proc { _1 + _2 }
p pn.call(1, 2), pn.arity, pn.parameters
l = -> { it * 10 }
p l.(2), l.arity, l.lambda?
l2 = -> { _1 + _2 }
p l2.(1, 2), l2.arity
p [1, 2].each_with_index.map { _1 * _2 }
p [[1, [2, 3]]].map { |a, (b, c)| a + b + c }
nested = [1, 2].map { |x| [10, 20].map { it + x } }
p nested
p (1..3).sum { it ** 2 }
it = 5
p it
p [1].map { it + 1 }
p [7].map { _1.then { it + 1 } }
