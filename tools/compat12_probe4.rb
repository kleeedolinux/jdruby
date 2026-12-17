def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { [1].any?(1, 2) }
t(2) { [1].all?(1, 2) }
t(3) { [1].none?(1, 2) }
t(4) { [1].one?(1, 2) }
class E12; include Enumerable; def each(*a); yield 1, 2; yield a; self; end; end
t(5) { E12.new.count([1, 2]) }
t(6) { E12.new.each_entry(:foo, "bar").to_a }
t(7) { E12.new.each_entry(:foo, "bar") { } }
t(8) { E12.new.map(&->(a, b) {}) ; E12.new.enum_for(:map).size }
t(9) { r = []; E12.new.map { |*a| r << a }; r }
t(10) { class N12 < Numeric; end; N12.new.div(0) }
t(11) { class N13 < Numeric; def to_f = Float::NAN; def real? = true; def <(o) = false; end; N13.new.polar }
t(12) { class N14 < Numeric; def to_r = 1; end; N14.new.quo(2) }
t(13) { class N15 < Numeric; end; o = N15.new; def o.test; end; :test }
t(14) { (2**64) <= (2**64).to_f.next_float.prev_float }
t(15) { 2**64 + 1 <= (2**64).to_f }
t(16) { 5328[0..-1] }
t(17) { 5328[3..1] }
t(18) { 0x10000.chr("CESU-8").bytes }
t(19) { ->(a, b) {}.method(:call); method(:t).curry(3) }
t(20) { def m2(a, b); end; method(:m2).curry(1) }
t(21) { def m3(a, b = 1); end; method(:m3).curry(3) }
t(22) { proc { |x| }.parameters(lambda: nil) }
t(23) { proc { |x| }.curry.binding }
