def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { Kernel.public_methods(false).include?(:__dir__) }
t(2) { Kernel.__dir__ == __dir__ }
t(3) { Kernel.private_instance_methods.include?(:__dir__) }
t(4) { open(7) }
t(5) { open(nil) }
t(6) { open(Object.new) }
t(7) { open("|echo c12") { } }
t(8) { o = Object.new; def o.to_open(*a) = [:opened, a]; open(o, "r") }
t(9) { open(__FILE__) { |f| f.gets.size > 0 } }
class C12B; def to_path = __FILE__; end
t(10) { open(C12B.new) { |f| f.class } }
m = Object.new
t(11) { eval("self", m.send(:binding)) == self }
t(12) { eval("self", m.__send__(:binding)) == self }
t(13) { x = 5; eval("x", send(:binding)) }
cls = Class.new { $c12 = eval("self", m.send(:binding)) }
t(14) { $c12 == cls }
t(15) { eval("self", m.instance_eval { binding }) == m }
