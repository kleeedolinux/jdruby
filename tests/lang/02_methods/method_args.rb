def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { def m1(a, b = a + 1, *c, d:, e: d * 2, **f, &g) = [a, b, c, d, e, f, g&.call] }
t { [m1(1, d: 0), m1(1, 2, 3, 4, d: 5, z: 6) { :blk }, m1(*[1, 2], **{d: 3})] }
t { def m2(*) = m3(*) }
t { def m3(*a) = a }
t { m2(1, 2) }
t { def m4(**) = m5(**) }
t { def m5(**k) = k }
t { m4(a: 1) }
t { def m6(...) = m3(...) }
t { m6(1, 2) }
t { def m7(a, b) = [a, b] }
t { m7(*[1, 2]) }
t { m7(1) }
t { m7(1, 2, 3) }
t { def m8(h) = h }
t { [m8({a: 1}), m8(a: 1), m8("k" => 1)] }
t { def m9(a, k: 1) = [a, k] }
t { [m9({k: 2}), m9({x: 2}), m9(5, k: 3)] }
t { m9(1, z: 2) }
t { def m10(*args, **opts) = [args, opts] }
t { [m10(1, {a: 2}), m10({a: 2}), m10(**{}), m10(*[], **{})] }
t { def m11(a, (b, c), d) = [a, b, c, d] }
t { m11(1, [2, 3], 4) }
t { def m12 = yield(1, 2) }
t { [m12 { |a| a }, m12 { |a, b, c| [a, b, c] }, m12 { |*a| a }] }
