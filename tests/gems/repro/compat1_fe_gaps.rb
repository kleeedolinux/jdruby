o = []
a = [1, 2]
def o.x=(v); $log << [:x, v]; end
$log = []
f = -> n { $log << n; n }
o2 = Object.new
def o2.[]=(i, v); $log << [:set, i, v]; end
o2[f.(1)], o2[f.(2)] = f.(3), f.(4)
p $log
begin
  case {a: 1}
  in {b:} then 1
  end
rescue NoMatchingPatternKeyError => e
  p [e.class, e.key, e.matchee]
end
r = (1..10).map { |i| (i == 3)..(i == 5) ? i : nil }.compact
p r
D = Class.new { define_method(:m) { return 7; 8 } }
p D.new.m
p __ENCODING__
eval("zz = 5"); p((eval("zz") rescue :ne))
b = binding; b.eval("yy = 3"); p b.eval("yy")
p defined?(puts)
begin; raise "x"; rescue; ensure; p $!; end
END { p :end1 }
BEGIN { p :begin1 }
