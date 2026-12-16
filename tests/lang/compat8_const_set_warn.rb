# Module#const_set / reassignment of an existing constant warns like CRuby (stderr merged)
$stderr = $stdout
module M; end
M.const_set(:X, 1)
M.const_set(:X, 2)
p M::X
Object.const_set(:CS8, 1)
Object.const_set(:CS8, 3)
p CS8
class C8; Y = 1; end
C8.const_set("Y", 5)
p C8::Y
