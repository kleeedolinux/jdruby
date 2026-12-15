def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [].fetch(0) }
t { [1, 2].first(-1) }
t { [1, 2].sample(-1) }
t { Array.new(-1) }
t { [1, 2].take(-1) }
t { [1, 2].combination }
t { [1, 2].freeze.push(3) }
t { [1, 2].freeze.map!(&:to_s) }
t { [1, 2, "a"].sort }
t { [1, 2].zip(1) }
t { [1, 2] * -1 }
t { [3, 1].sort_by }
t { [1, 2].fill }
t { [[1, 2], 3].to_h }
t { [1, 2].flatten(-1) }
t { [1, [2, [3, [4]]]].flatten(-1) }
