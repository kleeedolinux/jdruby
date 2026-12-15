def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { r = []; [1, 2, 3].each { |x| begin; raise "e#{x}" if x == 2; r << x; rescue => e; r << e.message; end }; r }
t { r = []; 3.times { |i| begin; next if i == 1; r << i; ensure; r << :ens; end }; r }
t { r = []; begin; [1, 2].each { |x| r << x; raise StopIteration }; rescue StopIteration; r << :stopped; end; r }
t { n = 0; begin; n += 1; raise "x" if n < 3; rescue; retry; end; n }
t { r = []; x = loop { r << 1; break :out if r.size > 2 }; [r, x] }
t { r = []; i = 0; while true; i += 1; next if i.odd?; r << i; break if i >= 6; end; r }
t { r = []; until r.size == 3 do r << r.size end; r }
t { v = [1, 2, 3].each_with_index.map { |x, i| next 0 if i == 0; x }; v }
t { catch(:found) { [[1, 2], [3, 4]].each { |row| row.each { |c| throw :found, c if c == 3 } }; nil } }
t { def early(x) = (return :neg if x < 0; :pos) }
t { [early(-1), early(1)] }
t { r = []; (1..3).each { |a| (1..3).each { |b| next if b == a; break if b > 2; r << [a, b] } }; r }
