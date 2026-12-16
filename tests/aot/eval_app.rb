# cg18: `jdruby build` of a script that compiles code at run time (eval in
# the interpreter + baseline tier of the executable, no libLLVM).
x = 10
b = binding
puts eval("x * 2", b)
eval("y = 5", b)
puts b.local_variable_get(:y)
class Calc; end
Calc.class_eval("def twice(v) = v * 2")
puts Calc.new.twice(21)
puts Calc.new.instance_eval { self.class.name }
src = (1..30).map { |i| "def m#{i}(a) = a + #{i}" }.join("\n")
eval(src)
s = 0
2000.times { |i| s += m7(i) + m30(i) }
puts s
puts eval("[__FILE__, __LINE__]", nil, "virt.rb", 42).inspect
