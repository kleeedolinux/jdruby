def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { 1.rationalize(0.1, 2) }
t(2) { 1.rationalize(Object.new) rescue $!.class }
t(3) { (2**64).size }
t(4) { (2**70).size }
t(5) { 5328[0, 13] }
t(6) { 0b1010[1..] }
t(7) { 1.div(0.0) }
t(8) { 5.polar }
t(9) { 1.0.quo(Object.new) }
t(10) { 1.quo("a") }
t(11) { Integer.singleton_method_added(:x) }
t(12) { class Numeric; def self.foo; end; end; :ok }
t(13) { o = Object.new; def o.singleton_method_added(n); end; 1.instance_eval { def zz; end; :foo } }
t(14) { 1.instance_exec { def zz2; end; :foo } }
t(15) { :sym.instance_eval { def zz3; end; :foo } }
t(16) { [1, 2].any?(1) { } }
t(17) { [1, 2].count(1) { } }
t(18) { [nil, 1].count(nil) }
t(19) { (1..3).each_entry(1) }
t(20) { Integer.instance_method(:magnitude) == Integer.instance_method(:abs) }
t(21) { 1 <= Object.new }
t(22) { 0x10000.chr("UTF-8").bytes }
t(23) { Module.new.set_temporary_name("a"); :ok }
t(24) { BasicObject.new.instance_eval { defined?(Kernel) } }
t(25) { def m_x; yield; end; eval("yield") }
t(26) { Module.new { alias_method "\xFF", :to_s } }
t(27) { "\xFF".to_sym }
t(28) { "a".send(:then, &Object.new) }
t(29) { case 1; when Class.new { private def self.===(x); true; end }; :y; else :n; end }
