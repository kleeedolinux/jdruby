def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { pr = proc { |a, b| [a, b] }; [pr.call(1), pr.call(1, 2, 3), pr.(1, 2), pr[1, 2], pr.yield(1, 2), pr.arity, pr.parameters, pr.lambda?] }
t { l = ->(a, b = 2) { [a, b] }; [l.call(1), l.(1, 3), l.arity, l.parameters, l.lambda?, l.curry.arity] }
t { [proc { |x| x }.call([1, 2]), lambda { |x| x }.call([1, 2]), proc { |x, | x }.call([1, 2]), proc { |*x| x }.call(1, 2), proc { |**k| k }.call(a: 1)] }
t { add = proc { |a, b| a + b }; [add.curry[1][2], add.to_proc.equal?(add), :upcase.to_proc.call("a"), method(:puts).to_proc.lambda?, add.hash == add.hash] }
t { c = 0; incr = proc { c += 1 }; 3.times(&incr); [c, incr.call, c] }
t { def make_counter = (n = 0; [-> { n += 1 }, -> { n }]) }
t { inc, get = make_counter; inc.(); inc.(); [get.(), inc.(), get.()] }
t { [proc { return 1 }.lambda?, Proc.new { 1 }.call, proc { next 5; 6 }.call, lambda { return 7; 8 }.call] }
t { gen = ->(x) { ->(y) { x + y } }; [gen.(1).(2), gen[10][5], [1, 2].map(&gen.(100))] }
t { sq = proc { |x| x * x }; [[1, 2, 3].map(&sq), (sq >> sq).(2), (sq << ->(x) { x + 1 }).(2), sq.ruby2_keywords.class] }
