$stderr = $stdout
module M; end
M.const_set(:X, 1)
M.const_set(:X, 2)
p M::X
Object.const_set(:CG29Y, 1)
Object.const_set(:CG29Y, 3)
p CG29Y
$VERBOSE = nil
M.const_set(:X, 4)
p M::X
