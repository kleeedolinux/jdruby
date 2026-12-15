def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [[[1, 2], [3, 4]].map { |a, b| a + b }, [[1, [2, 3]]].map { |a, (b, c)| [a, b, c] }, [1, 2].map { |x, y| [x, y] }, [[1, 2]].each_with_index.map { |(a, b), i| a + b + i }] }
t { def y1 = yield(1, 2) }
t { [y1 { |a| a }, y1 { |a, b| b }, y1 { |*a| a }, y1 { |a, b, c| c }, y1 { |a, (b, c)| b }] }
t { def y2 = yield([1, 2]) }
t { [y2 { |a| a }, y2 { |a, b| b }, y2 { |*a| a }, y2 { |a, *b| b }] }
t { [proc { |a, b = 5| [a, b] }.call(1), proc { |a, *b, c| [a, b, c] }.call(1, 2, 3, 4), proc { |k: 1| k }.call(k: 2), proc { |a, k: 0| [a, k] }.call(1, k: 3)] }
t { def bp(&b) = b }
t { [bp { 1 }.class, bp.nil?, bp(&:upcase).call("x"), bp(&nil), block_given?] }
t { def gv = block_given? }
t { [gv, gv {}, gv(&nil)] }
t { c = 0; inc = -> { c += 1 }; 3.times(&inc); c }
t { x = 10; [1].each { |i; x| x = i }; x }
t { [1, 2, 3].each_with_object([]).with_index { |(v, acc), i| acc << v * i } }
t { counter = Enumerator.new { |y| 3.times { |i| y.yield i, i * 2 } }; counter.to_a }
t { [[1, 2, 3].map { it * 10 }, [[1, 2]].map { _1 + _2 }, [3, 4].each_with_index.map { _1 * _2 }] }
t { def ret_from_proc = [1, 2].each { |x| return x * 100 } }
t { ret_from_proc }
