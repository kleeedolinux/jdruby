def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { [1, 2].lazy.zip([], Object.new) }
t(2) { r = []; x = [1, 2].lazy.zip([3]) { |v| r << v }; [x, r] }
t(3) { [1, 2].lazy.zip([3], 4..).to_a }
t(4) { [1, 2].lazy.zip([3]).class }
t(5) { Class.new(Enumerator::Product).new([1]).inspect.sub(/0x\h+/, "X") }
t(6) { Enumerator::Product.new([1], [2]).inspect }
t(7) { Enumerator::Chain.new([1], [2]).inspect }
t(8) { ([1].each + [2]).inspect }
t(9) { e = Enumerator::Product.new([1]); e.send(:initialize_copy, [1].each) }
t(10) { e = Enumerator::Product.new([1], [2]); e.dup.to_a }
