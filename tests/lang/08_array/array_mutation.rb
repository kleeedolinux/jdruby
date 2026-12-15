def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { a = [1, 2]; [a.push(3, 4), a.pop, a.shift, a.unshift(0), a.append(9), a.prepend(-1), a.pop(2), a.shift(2), a] }
t { a = [3, 1, 2]; [a.sort!, a.reverse!, a.map! { |x| x * 2 }, a.select! { |x| x > 2 }, a.reject! { |x| x > 5 }, a] }
t { a = [1, 1, 2, nil, 3, nil]; [a.uniq!, a.compact!, a.compact!, a.uniq!, a] }
t { a = [[1, [2]], 3]; [a.flatten!, a.flatten!, a] }
t { a = [1, 2, 3, 4]; [a.keep_if(&:even?), a.delete_if { |x| x == 2 }, a] }
t { a = [1, 2, 3]; [a.insert(1, :a, :b), a.insert(-2, :c), a.fill(0, 1, 2), a.fill { |i| i * i }] }
t { a = [1, 2, 3]; [a.concat([4], [5]), a.replace([9]), a.clear, a.empty?] }
t { a = [1, 2, 3].freeze; a << 4 }
t { a = [5, 3, 1]; a.sort_by! { |x| x }; [a, a.rotate, a.rotate(-1), a.rotate!(2), a] }
t { a = [1, 2, 3, 4, 5]; [a.shuffle(random: Random.new(1)).size, a.filter_map { |x| x * 2 if x.odd? }, a.each_slice(2).to_a] }
