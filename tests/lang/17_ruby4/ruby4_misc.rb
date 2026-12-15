def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [RUBY_VERSION >= "3.4", [1, 2, 3].sum { it }, [[1, 2]].map { |(a, b)| a * b }, "x".then { it * 2 }, {a: 1}.map { |k, v| [k, v] }] }
t { [{"a" => 1}.inspect, {a: 1}.inspect, {1 => :x}.to_s, {"a b": 1}.inspect, {nil => 1}.inspect] }
t { [[1, 2, 3].each_slice(2).to_a, Hash.new(capacity: 4), Set[1, 2].class.ancestors.include?(Enumerable), Data.define(:v).new(v: 1).v] }
r = ("x" in String); p r
r = (5 in Integer => n); p [r, n]
t { ["Foo".match?(/foo/i), "a-b-c".tr("-", " ")] }
t { [Comparable.instance_methods.sort, Kernel.instance_method(:then).owner, 3.clamp(..2), 0.clamp(1..), "b".clamp("a".."c")] }
t { x = [1, [2, 3]]; x => [a, [b, *c]]; [a, b, c] }
t { h = {name: "n", meta: {id: 7}}; h => {meta: {id:}}; id }
v = 5
r = case v
    in Integer | Float => n if n > 3 then :big
    else :small
    end
p r
t { def anon_fwd(*, **, &) = target(*, **, &) }
t { def target(*a, **k, &b) = [a, k, b ? b.call : nil] }
t { [anon_fwd(1, x: 2) { :blk }, anon_fwd] }
t { def endless_m(x) = x * 2 }
t { [endless_m(4), "#{endless_m(1)}"] }
