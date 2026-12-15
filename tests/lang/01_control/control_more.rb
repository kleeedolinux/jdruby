def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [(1 if true), (1 if false), (1 unless false), (true ? :a : :b), (nil || :d), (false or :e), (1 and 2), (nil && 1), !nil, (not true)] }
t { x = 0; x += 1 while x < 5; x }
t { x = 10; x -= 1 until x < 3; x }
t { r = []; for i in 1..3 do r << i * 2 end; [r, i] }
t { r = []; [1, 2, 3, 4].each { |v| next if v.even?; r << v }; r }
t { r = []; 1.step(10, 3) { r << _1 }; r }
t { r = (1..10).each { |v| break v * 100 if v == 4 }; r }
t { r = []; i = 0; begin; i += 1; r << i; end while i < 3; r }
t { r = []; loop do r << r.size; break if r.size > 2 end; r }
t { v = case 5 when 1..3 then :low when 4..6 then :mid else :high end; v }
t { v = case "hello" when /^h/ then :h when String then :s end; v }
t { v = case 7 when Integer, Float then :num end; v }
t { v = case when 1 > 2 then :a when 2 > 1 then :b end; v }
t { v = case :x when :y then 1 end; v }
t { a, b, *c = 1, 2, 3, 4; [a, b, c] }
t { a, (b, c), d = 1, [2, 3], 4; [a, b, c, d] }
t { a = b = 5; [a, b] }
t { h = {}; h[:x] ||= 1; h[:x] ||= 2; h[:y] &&= 3; h }
t { s = nil; [s&.length, "ab"&.length, s.to_a] }
t { [__LINE__.class, __FILE__.end_with?(".rb"), __method__, defined?(yield), defined?(super), defined?(String), defined?(@iv), defined?($gv)] }
t { [1.then { _1 + 1 }, (1..3).each_slice(2).map(&:sum), [1, 2, 3].each_with_index.reject { |v, i| i == 1 }.map(&:first)] }
