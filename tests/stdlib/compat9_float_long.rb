max = 2**63 - 1
p [1, 2][max.to_f.prev_float], [1, 2][-max.to_f]
begin; [1][2.0**63]; rescue RangeError => e; p e.class; end
p 9.2e18.to_i, Integer(9.2e18)
