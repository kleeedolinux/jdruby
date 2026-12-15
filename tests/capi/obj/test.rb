require "obj"

def t(label)
  r = yield
  puts "#{label}: #{r.inspect}"
rescue Exception => e
  puts "#{label}: raised #{e.class}: #{e.message}"
end

t("classes") { CapiObj.classes }
t("new") { CapiObj.new(1, "a").last }
t("greet super") { CapiObj::Derived.new.greet("bob") }
t("mixin") { CapiObj::Derived.new.hi }
t("ancestors") { CapiObj::Derived.ancestors.take(4) }
t("alloc_init") { CapiObj.alloc_init }
class RubySub < CapiObj::Derived
  def greet(w) = super + "!"
end
t("ruby subclass") { RubySub.new(3).greet("amy") }
t("consts") { CapiObj.consts }
t("const missing") { CapiObj.const_missing_ }
o = Object.new
o.instance_variable_set(:@ruby_set, :r)
t("ivars") { CapiObj.ivars(o) }
t("ivars seen from ruby") { o.instance_variables.sort }
t("cvars") { CapiObj.cvars }
t("cvars ruby") { CapiObj::Base.class_variable_get(:@@count) }
$capi_ruby = :ruby_side
t("gvars") { CapiObj.gvars }
t("c var") { $capi_c_var }
t("c var set") { $capi_c_var = [1, 2]; CapiObj.gvar_c }
t("ro var") { $capi_ro }
t("ro var set") { $capi_ro = 1 }
t("objs") { CapiObj.objs("str") }
t("eval") { CapiObj.eval("1 + 2 * 3") }
t("require") { CapiObj.require("English") }
t("struct") { CapiObj.struct }
t("range") { CapiObj.range(2..5) }
t("range excl") { CapiObj.range(-3...-1) }
t("range endless") { CapiObj.range(3..) }
t("new_range") { CapiObj.new_range }
t("time") { CapiObj.time }
t("marshal") { CapiObj.marshal([1, "two", { three: 3.0 }, nil]) }
t("singleton") { x = Object.new; [CapiObj.singleton(x), x.hi] }
t("undef before") { CapiObj::Derived.new.to_remove }
CapiObj.undef
t("undef after") { CapiObj::Derived.new.to_remove }
t("warn") { $stderr = $stdout; CapiObj.warn; $VERBOSE = true; CapiObj.warn; $VERBOSE = false; $stderr = STDERR; :warned }
t("gc") { CapiObj.gc }
