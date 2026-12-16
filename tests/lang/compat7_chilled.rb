# compat7: chilled String warnings on clone, singleton_class, instance_variable_set.
$stderr = $stdout
Warning[:deprecated] = true
def lit = "chilled"
a = lit.clone
a << "-x"
p a
lit.singleton_class
lit.instance_variable_set(:@iv, 1)
b = :sym.to_s.clone
b << "!"
p b
:sym.to_s.singleton_class
c = lit.clone(freeze: false)
c << "y"
p c
d = lit.dup
d << "z"
p d
Warning[:deprecated] = false
lit.singleton_class
p :done
