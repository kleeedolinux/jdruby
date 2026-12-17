def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { [1, 2].values_at(5..7) }
t(2) { [].values_at(0..2) }
t(3) { [1, 2].values_at(1..3) }
class MyHash < Hash; end
t(4) { MyHash[1, 2].merge({3 => 4}).class }
t(5) { {a: 1}.each_pair(&->(k, v) {}) }
t(6) { {a: 1}.each(&->(k, v) {}) }
t(7) { ->(a, b) {}.curry(3) }
t(8) { ->(a, b = 1) {}.curry(3) }
t(9) { method(:t).curry(5) }
t(10) { pr = proc {}; Proc.new(&pr).equal?(pr) }
t(11) { pr = proc {}; lambda(&pr) }
t(12) { proc { |x| }.parameters(lambda: true) }
t(13) { proc { |x = 1, y| }.parameters }
t(14) { a = [1, 2, 3]; r = []; a.permutation { |x| r << x; a.pop if r.size == 1 }; r }
t(15) { a = [1, 2, 3]; a.uniq { |x| a.clear if x == 1; x } }
t(16) { "a".end_with?("\xA9".b) }
t(17) { "é".end_with?("\xA9") }
t(18) { "hello".delete("") }
t(19) { "hello".delete("lo", "") }
t(20) { "hあ".valid_encoding? }
t(21) { "\xff".force_encoding("UTF-8").chop.valid_encoding? }
t(22) { +"a".frozen? }
t(23) { s = "abc".freeze; (+s).equal?(s) }
t(24) { "\x00a".lstrip }
t(25) { "a\x00".rstrip }
t(26) { "a".encode("UTF-16LE").rstrip }
t(27) { "a".force_encoding("UTF-16").to_c }
t(28) { "ab".byterindex("b", 5) }
t(29) { "hello".rindex("o", 5) }
t(30) { s = +"hello"; s.sub(/l/) { s << "x"; "y" } }
t(31) { s = +""; s << 0x81.ord; s.encoding }
t(32) { s = "".encode("US-ASCII"); s << 256 }
t(33) { s = +"".b; s << 256 }
t(34) { Regexp.new("\\") }
t(35) { Regexp.new("\\xn") }
t(36) { Regexp.allocate.options }
t(37) { Regexp.last_match(Object.new) }
t(38) { /(a)/ =~ "a"; Regexp.last_match(5) }
t(39) { /(?<x>a)/ =~ "a"; Regexp.last_match(:y) }
t(40) { Regexp.union("あ".encode("EUC-JP"), "a").encoding }
t(41) { /a/.hash == /a/n.hash }
t(42) { "\xA4\xA2".force_encoding("EUC-JP").dump }
t(43) { [1, 2].hash == [1, 2].hash }
t(44) { {}.compare_by_identity.merge!(1 => 2) }
t(45) { [:a].inspect.encoding }
t(46) { "a".upto("c".encode("EUC-JP")).to_a }
