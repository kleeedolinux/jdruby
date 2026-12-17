def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { 1.rationalize(0.1, 2) }
t(2) { [1.rationalize, 1.rationalize(0.5)] }
t(3) { [(2**64).size, (2**70).size, (2**128 - 1).size, (-(2**64)).size, 1.size] }
t(4) { 1.instance_eval { def zz; end; :foo } }
t(5) { 1.instance_exec { def zz2; end; :foo } }
t(6) { :sym.instance_eval { def zz3; end; :foo } }
t(7) { 1.5.instance_eval { def zz4; end; :foo } }
t(8) { nil.instance_eval { def zz5; :nil_m; end }; nil.zz5 }
t(9) { o = Object.new; o.instance_eval { def zz6; :o_m; end }; o.zz6 }
t(10) { String.class_eval { def zz7; :s; end }; "".zz7 }
t(11) { 1.instance_eval { [1].map { |x| x + self } } }
t(12) { Module.new { alias_method "\xFF", :to_s } }
t(13) { Module.new { alias_method "ok", :to_s }.instance_methods(false) }
t(14) { "a".send(:then, &Object.new) }
t(15) { [1].each(&Object.new) }
t(16) { def m12(&b) = b; m12(&1) }
o = Object.new
def o.foo(k, v); end
def o.bar(kv); kv; end
t(17) { { "a" => 1 }.each_pair(&o.method(:foo)) }
t(18) { { "a" => 1 }.each(&o.method(:bar)) }
t(19) { {}.each_pair(&o.method(:foo)) }
t(20) { (1 << 64).instance_eval { def foo; end } }
