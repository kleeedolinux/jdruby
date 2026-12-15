b = binding
b.eval("nv = 41")
p b.eval("nv + 1")
p b.local_variable_defined?(:nv), b.local_variables.include?(:nv)
x = 5
p eval("x * 2")
eval("x = 6")
p x
def mk
  y = 1
  binding
end
bb = mk
bb.eval("z = y + 1")
p bb.eval("[y, z]")
bb.local_variable_set(:w, 9)
p bb.eval("w"), bb.local_variable_get(:w)
p eval("[1, 2].map { |q| q + x }")
c = 0
3.times { b.eval("c += 1") }
p c
