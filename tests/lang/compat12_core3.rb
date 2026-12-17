def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
class E12; include Enumerable; def each(*a); yield 1, 2; yield a; self; end; end
t(1) { E12.new.each_entry(:foo, "bar").to_a }
t(2) { r = []; E12.new.each_entry(:foo, "bar") { |x| r << x }; r }
t(3) { [1, 2].each_entry(1) { } }
class N14 < Numeric; def to_r = 1; end
t(4) { N14.new.quo(2) }
class N16 < Numeric; def to_r = Rational(3, 2); end
t(5) { N16.new.quo(2) }
class N15 < Numeric; end
t(6) { o = N15.new; def o.test; end; :test }
t(7) { 1.0.singleton_method_added(:zz) }
t(8) { [2**64 + 1 <= (2**64).to_f, 2**64 + 1 > (2**64).to_f, 2**64 < (2**64).to_f, (2**64).to_f < 2**64 + 1] }
t(9) { [(2**53) + 1 > (2**53).to_f, -(2**53) - 1 < -(2**53).to_f, 3 < 3.5, 2.5 >= 2] }
t(10) { [5328[0..-1], 5328[3..1], 5328[3...3], 5328[1..3], 5328[2..], 5328[..3]] }
t(11) { 0x10000.chr("CESU-8").bytes }
t(12) { [0x41.chr("CESU-8").bytes, 0xFFFF.chr("CESU-8").bytes, 0x10FFFF.chr("CESU-8").bytes] }
def m3(a, b = 1); end
t(13) { method(:m3).curry(3) }
t(14) { method(:m3).curry(0) }
t(15) { method(:m3).curry(2).call(1).call(2) }
def m4(a, *r); [a, r]; end
t(16) { method(:m4).curry(3)[1][2][3] }
