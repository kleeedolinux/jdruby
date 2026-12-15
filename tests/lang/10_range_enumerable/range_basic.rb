def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [(1..5).to_a, (1...5).to_a, ('a'..'e').to_a, (1..0).to_a, (1.0..2.0).include?(1.5), (1..10).step(3).to_a, (1..10) % 4] }
t { [(1..5).sum, (1..5).reduce(:*), (1..5).min, (1..5).max, (1...5).max, (1..5).minmax, (1.5..3).min, (1..5).size, (1...5).size] }
t { (1.0..5).size }
t { [(1..), (..5), (1..nil).first(3), (..5).include?(2), (1..).size, (1..5).cover?(2..3), (1..5).cover?(0..3), (1..5) === 3, (1..5).include?(5.5)] }
t { [(1..5).begin, (1..5).end, (1...5).exclude_end?, (1..5).first, (1..5).first(2), (1..5).last, (1..5).last(2), (1..5).count, ("a".."c").count] }
t { [(1..5).to_s, (1...5).inspect, ("a".."b").inspect, (1..nil).inspect, (nil..1).inspect, (1..5).hash == (1..5).hash, (1..5) == (1..5), (1..5).eql?(1..5), (1..5) == (1...6)] }
t { [(1..10).select(&:even?), (1..10).each_slice(4).to_a, (1..3).flat_map { [_1, _1] }, (1..3).each_with_object([]) { |x, a| a.unshift(x) }, (1..6).partition(&:odd?)] }
t { [(1..3).step(0.5).to_a, 1.step(10, 3).to_a, 10.step(1, -3).to_a, 1.0.step(2.0, 0.25).to_a, (1..2).step(0.5).map { _1 * 2 }] }
t { (1..5).step(0).to_a }
t { [('a'..'zz').count, ('A'..'C').include?("B"), ('a'..'z').cover?("bb"), ('a'..'z').include?("bb"), (Time.at(0)..Time.at(10)).cover?(Time.at(5))] }
t { [(1..10).bsearch { _1 >= 7 }, (0.0..100.0).bsearch { |x| x >= 33.5 }, (1..3).reverse_each.to_a, (1..3).entries, (1..4).each_cons(2).count] }
t { [Range.new(1, 3).to_a, Range.new(1, 3, true).to_a, (1..3).frozen?, (1..3).dup.frozen?, (1..3).sum { _1 * 2 }, (-5..-1).to_a.map(&:abs)] }
