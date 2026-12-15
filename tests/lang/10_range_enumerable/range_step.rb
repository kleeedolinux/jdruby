def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [1.step(10, 4).to_a, 1.0.step(2.0, 0.5).to_a, 10.step(1, -4).to_a, 1.step(by: 2, to: 7).to_a, (0.0..1.0).step(0.25).to_a, (1..10).step(3).size] }
t { [(1..10).step(2).map { _1 * 10 }, (1..).step(3).first(3), 1.step(3).to_a, (1..2).step(0.5).include?(1.5), ((1..10) % 3).to_a, (1..10).step(3).class] }
t { [(1..10).step(4).inspect, 1.step(10, 3).inspect, 1.0.step(2.0, 0.5).inspect, (1..10).step(2).begin, (1..10).step(2).end, (1..10).step(2).step] }
t { [('a'..'e').step(2).to_a, (1..10).each_slice(3).map(&:sum), (1...10).step(3).to_a] }
t { r = []; (1..3).step { r << _1 }; 1.step(9, 4) { r << _1 }; r }
t { [(1..10).step(3).last(2), (1..10).step(3).first(2), (1..10).step(3).to_a.reverse, (1..10).step(3).sum] }
