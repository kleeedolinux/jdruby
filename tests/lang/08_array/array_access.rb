def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { a = [1, 2, 3, 4, 5]; [a[0], a[-1], a[1, 2], a[1..], a[5], a[6], a[5, 1], a[6, 1], a[-6], a.at(2), a.dig(0)] }
t { a = [1, 2, 3, 4, 5]; [a.first, a.first(2), a.last(2), a.take(3), a.drop(3), a.values_at(0, 2, 10), a.fetch(1), a.fetch(10, :d), a.fetch(10) { |i| i * 2 }] }
t { [1, 2, 3].fetch(10) }
t { [1, 2, 3].fetch(-10) }
t { a = [1, 2, 3]; a[5] = 6; a }
t { a = [1, 2, 3]; a[1, 1] = [:x, :y]; a }
t { a = [1, 2, 3]; a[0..1] = 9; a }
t { a = [1, 2, 3]; a[-1] = :z; a }
t { a = [1, 2, 3]; a[-5] = 1 }
t { a = [1, 2, 3, 4]; [a.slice!(1, 2), a] }
t { a = [1, 2, 3, 4]; [a.delete_at(1), a.delete(4), a.delete(9) { :nf }, a] }
t { [[1, 2, 3].sample.class, [1, 2, 3].shuffle.size, [3, 1, 2].minmax, [].first, [].first(2), [].last] }
