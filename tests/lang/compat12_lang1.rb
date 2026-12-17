def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
sup = Class.new { def a(arg) = [:sup, arg]; def b(*x) = [:supb, x] }
k = Class.new(sup) do
  define_method(:a) { |arg| super }
  define_method(:b) { |arg| super(arg) }
  define_method(:c) { |arg| [1].map { super } } rescue nil
end
t(1) { k.new.a(:x) }
t(2) { k.new.b(:y) }
k2 = Class.new(sup) { def a(arg) = [1].map { super }.first }
t(3) { k2.new.a(:z) }
t(4) { 1.instance_eval { alias foo to_s } }
t(5) { :blah.instance_eval { alias foo to_s } }
t(6) { o = Object.new; o.instance_eval { alias foo to_s }; o.respond_to?(:foo) }
t(7) { String.class_eval { alias c12_foo to_s }; "q".c12_foo }
