def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
inf = (0..Float::INFINITY).lazy
t(1) { inf.to_enum(:with_index, 10).first(3) }
t(2) { inf.to_enum(:each_slice, 2).map { |a| a.first * a.last }.first(4) }
t(3) { [1, 2].lazy.to_enum(:with_index).to_a }
t(4) { [1, 2].lazy.enum_for(:each_with_index).to_a }
t(5) { [1, 2].lazy.zip([], Object.new) }
t(6) { [1, 2].lazy.zip([3]) { |x| p x } }
t(7) { [1, 2, 3].lazy.chunk { |x| x.odd? }.first(2) }
t(8) { (1..Float::INFINITY).lazy.chunk { |x| x.odd? }.first(2) }
t(9) { Class.new(Enumerator::Product).new([1]).inspect }
t(10) { Enumerator::Product.new([1], [2]).inspect }
t(11) { e = Enumerator::Product.new([1]); e.send(:initialize_copy, [1].each) }
t(12) { [1].each.with_index(1.5).to_a }
