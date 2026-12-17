def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { [1, 2].values_at(5..7) }
t(2) { [].values_at(0..2) }
t(3) { [1, 2].values_at(1..3, 4...6, 3.., 0) }
t(4) { [1, 2, 3].values_at(5..-1, 5..1) }
class MyHash < Hash; end
t(5) { MyHash[1, 2].merge({3 => 4}).class }
t(6) { h = MyHash[1, 2]; h.merge.equal?(h) }
t(7) { {a: 1}.each_pair(&->(k, v) {}) }
t(8) { {a: 1}.each(&->(k, v) {}) }
t(9) { r = []; {a: 1}.each(&->(kv) { r << kv }); r }
t(10) { r = []; {a: 1}.each { |k, v| r << [k, v] }; r }
t(11) { r = []; {a: 1}.map(&->(k, v) { r << k }); r }
t(12) { "é".end_with?("\xA9") }
t(13) { "\xA9".end_with?("\xA9") }
t(14) { "aé".end_with?("é") }
t(15) { "abc".end_with?("bc", "x") }
t(16) { Regexp.new("\\") }
t(17) { Regexp.new("\\xn") }
t(18) { Regexp.new("\\x41").source }
t(19) { Regexp.new("\\\\x") =~ "\\x" }
t(20) { Regexp.allocate.options }
t(21) { /a/i.options }
