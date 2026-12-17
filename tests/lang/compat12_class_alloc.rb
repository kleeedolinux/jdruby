def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
k = Class.allocate
t(1) { [k.class, k.name, k.constants, k.methods.nil?, k.instance_methods(false)] }
t(2) { k.superclass }
t(3) { k.new }
t(4) { k.allocate }
t(5) { k.send(:initialize, Class) }
t(6) { Class.new.superclass }
t(7) { Class.new { def x = 1 }.new.x }
