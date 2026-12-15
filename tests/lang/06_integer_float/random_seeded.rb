def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { r = Random.new(42); [r.rand(100), r.rand(100), r.rand, r.rand(1.5), r.rand(10..20), r.rand(1.0...2.0), r.bytes(4).bytes] }
t { [Random.new(1).rand(2**64), Random.new(2**40).rand(1000), Random.new(0).rand(7), Random.new(-3).rand(50)] }
t { [[1, 2, 3, 4, 5].shuffle(random: Random.new(3)), (1..10).to_a.sample(random: Random.new(9)), (1..20).to_a.sample(3, random: Random.new(1)), (1..50).to_a.sample(15, random: Random.new(2))] }
t { srand(1234); a = [rand(10), rand(10), rand]; srand(1234); a == [rand(10), rand(10), rand] }
t { srand(7); [rand(100), [1, 2, 3].shuffle, [1, 2, 3].sample, Random.rand(5)] }
t { [Random.new(5).seed, Random.new(5) == Random.new(5), Random.new(5).rand(10) == Random.new(5).rand(10)] }
t { Random.new(1).rand(0) }
t { Random.new(1).rand(-5) }
t { Random.new(1).rand(1..0) }
t { [rand(0).class, rand(1.5).class, rand(2..2), rand(nil).class, Random.new_seed.class] }
