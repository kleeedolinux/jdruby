require "exc"

def t(label)
  r = yield
  puts "#{label}: #{r.inspect} log=#{CapiExc.log.inspect}"
rescue Exception => e
  puts "#{label}: raised #{e.class}: #{e.message} log=#{CapiExc.log.inspect}"
end

class MyErr < StandardError; end

t("raise") { CapiExc.raise(ArgumentError, "x") }
t("raise rescued in ruby") { begin; CapiExc.raise(TypeError, :s); rescue TypeError => e; [:rescued, e.message]; end }
t("raise retry") { n = 0; begin; n += 1; CapiExc.raise(RuntimeError, n) if n < 3; n; rescue; retry; end }
t("protect ok") { CapiExc.protect(-> { 5 }) }
t("protect raise") { CapiExc.protect(-> { raise MyErr, "m" }) }
t("protect c raise") { CapiExc.protect(-> { CapiExc.raise(IOError, "io") }) }
t("protect throw") { catch(:x) { CapiExc.protect(-> { throw :x, 3 }) } }
t("protect_rethrow") { CapiExc.protect_rethrow(-> { raise "again" }) }
t("protect_rethrow ok") { CapiExc.protect_rethrow(-> { 1 }) }
t("protect_rethrow throw") { catch(:y) { CapiExc.protect_rethrow(-> { throw :y, :thrown }) } }
t("rescue2 match") { CapiExc.rescue2(-> { raise ArgumentError, "a" }) }
t("rescue2 match2") { CapiExc.rescue2(-> { raise TypeError, "t" }) }
t("rescue2 nomatch") { CapiExc.rescue2(-> { raise IOError, "i" }) }
t("rescue2 ok") { CapiExc.rescue2(-> { :fine }) }
t("rescue std") { CapiExc.rescue(-> { raise "std" }) }
t("rescue non-std") { CapiExc.rescue(-> { raise NotImplementedError, "ni" }) }
t("ensure ok") { CapiExc.ensure(-> { 1 }) }
t("ensure raise") { CapiExc.ensure(-> { raise "boom" }) }
t("ensure throw") { catch(:z) { CapiExc.ensure(-> { throw :z, 7 }) } }
t("yield_ensure break") { CapiExc.yield_ensure { break :brk } }
t("yield_ensure next") { CapiExc.yield_ensure { next :nxt } }
t("yield_twice") { CapiExc.yield_twice { |x| x * 10 } }
t("yield_twice break") { CapiExc.yield_twice { |x| break :early if x == 1 } }
t("yield_twice raise") { CapiExc.yield_twice { |x| raise "in yield #{x}" if x == 2 } }
def ret_through_c
  CapiExc.yield_twice { |x| return [:returned, x] }
  :not_reached
end
t("return through c") { ret_through_c }
t("iter_break") { CapiExc.iter_break([1, 2, 3, 4]) }
t("block_raise") { CapiExc.block_raise([1, 2, 3]) }
t("catch") { CapiExc.catch }
t("sys_fail") { CapiExc.sys_fail }
t("exc_raise") { begin; CapiExc.exc_raise(MyErr); rescue MyErr => e; [e.message, e.instance_variable_get(:@extra)]; end }
t("nest") { CapiExc.nest(5, ->(d) { CapiExc.nest(d, nil) }) rescue [$!.class, $!.message] }
nester = nil
nester = ->(d) { d == 0 ? CapiExc.nest(0, nil) : CapiExc.nest(d, nester) }
t("nest deep") { CapiExc.nest(40, nester) }
t("nest_protect") { CapiExc.nest_protect(30, nester) }
t("nest_protect mixed") { CapiExc.nest_protect(10, ->(d) { begin; nester.(d); rescue IndexError; :fixed; end }) }
t("ruby ensure around c") { r = []; begin; begin; CapiExc.raise(RuntimeError, "e"); ensure; r << :ens; end; rescue => e; r << e.message; end; r }
t("check_type ok") { CapiExc.check_type([]) }
t("check_type bad") { CapiExc.check_type("s") }
t("check_type nil") { CapiExc.check_type(nil) }
t("frozen") { CapiExc.frozen("a".freeze) }
t("frozen ok") { CapiExc.frozen(+"a") }
t("funcall missing") { CapiExc.funcall_missing(5) }
t("after all") { [$!, :done] }
1000.times { CapiExc.protect(-> { raise "loop" }) }
t("protect loop") { :survived }
