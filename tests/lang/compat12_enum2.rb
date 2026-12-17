def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
o40 = Object.new; def o40.size = 40; def o40.each; end
oi = Object.new; def oi.size = Float::INFINITY; def oi.each; end
on = Object.new; def on.size = nil; def on.each; end
os = Object.new; def os.size = "x"; def os.each; end
t(1) { [Enumerator::Chain.new(o40, oi, on).size, Enumerator::Chain.new(o40, on, oi).size, Enumerator::Chain.new(o40, os).size, Enumerator::Chain.new(o40, o40).size] }
c = Object.new; def c.call = 42
t(2) { Enumerator.new(c) {}.size }
t(3) { Enumerator.new(-> { 7 }) {}.size }
t(4) { Enumerator.new(5) {}.size }
ex = StandardError.new("boom")
en = Enumerator.new { |y| y << 1; raise ex }
t(5) { 4.times.map { en.next rescue $!.message } }
en2 = Enumerator.new { |y| y << 1 }
t(6) { 3.times.map { en2.next rescue $!.class } }
t(7) { [(nil..nil).include?(1), (nil..nil).include?(1.0), (nil..nil).include?(1r), (nil..nil).include?(Time.at(0))] }
t(8) { (nil..nil).include?("a") }
t(9) { (nil..nil).include?(:a) }
t(10) { a = [1, 2]; e = a.permutation; a << 3; e.to_a.size }
t(11) { a = [1, 2, 3]; e = a.combination(2); a << 4; [e.to_a.size, e.size] }
t(12) { a = [1, 2]; e = a.permutation; [e.next, e.next, (e.next rescue $!.class)] }
r = []
o1 = Object.new; o1.define_singleton_method(:rewind) { r << 1 }
o2 = Object.new; o2.define_singleton_method(:rewind) { r << 2 }
t(13) { Enumerator::Product.new(o1, [1], o2).rewind; r }
t(14) { a = [1, 2, 3]; a.uniq { |x| a << x + 10 if a.size < 6; x } }
t(15) { a = [1, 1, 2]; [a.uniq! { |x| a << 9 if a.size < 4; x }, a] }
t(16) { [3, 1, 3].uniq! }
