def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { e = [1, 2, 3].each; [e.next, e.next, e.next, (begin; e.next; rescue StopIteration => x; x.class; end)] }
t { e = [1, 2].each; [e.next, e.peek, e.next, (e.peek rescue :stop), e.rewind.next] }
t { e = Enumerator.new { |y| y << 1 << 2; y.yield 3; :done }; [e.to_a, e.next, e.take(2), e.size, e.first, e.include?(3), e.map { _1 * 2 }] }
t { fib = Enumerator.new { |y| a, b = 0, 1; loop { y << a; a, b = b, a + b } }; [fib.take(8), fib.first(3), fib.lazy.select(&:odd?).first(4), fib.each_slice(2).first(2)] }
t { [[1, 2, 3].each.with_index.to_a, [1, 2, 3].map.with_index { |x, i| x * i }, [1, 2].each_with_index.to_a, %w[a b].each.with_index(1).map { |s, i| "#{i}#{s}" }] }
t { [[1, 2, 3].each.size, (1..10).each_slice(3).size, 5.times.size, loop { break 7 }] }
t { [].each.next }
t { [Enumerator.produce(1) { _1 + 1 }.take(3), Enumerator.produce([0, 1]) { |a, b| [b, a + b] }.take(5).map(&:first), [1, 2].each + [3], ([1].each + [2]).to_a] }
t { [3.times.to_a, 3.times.map { _1 * 2 }, 1.upto(4).select(&:even?), 4.downto(1).to_a, "abc".each_char.to_a, {a: 1}.each.to_a] }
t { g = (1..3).each; r = []; loop { r << g.next }; r }
t { [[4, 5].each_with_index.to_h, %w[a b c].each_with_index.select { |c, i| i > 0 }.map(&:first), [1, 2, 3].each_slice(2).with_index.to_a] }
t { [(1..3).each_entry.to_a, [[1, 2], [3, 4]].each_entry.to_a, [1, 2, 3].each.lazy.map { _1 + 1 }.force, (1..4).each_cons(2).map { _1 + _2 }] }
