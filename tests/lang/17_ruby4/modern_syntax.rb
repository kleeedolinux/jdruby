def sq(x) = x * x
p sq(3), [1, 2, 3].map { it * 2 }, [1, 2, 3].map { _1 + 1 }, [[1, 2]].map { |(a, b)| a + b }
h = {name: "a", n: 1}
case h
in {name:, n:}
  p({name:, n:})
end
def fwd(*, **, &) = tgt(*, **, &)
def tgt(*a, **k, &b) = [a, k, b&.call]
p fwd(1, 2, x: 3) { :b }
p [1, 2, 3].sum { it }, 5.then { it + 1 }, [3, 1, 2].sort_by { -it }, [1, 2, 3, 4].each_slice(2).map { it.sum }
arr = [1, 2, 3]
arr => [first, *]
p first
D = Data.define(:a, :b)
p D.new(a: 1, b: 2), D.new(1, 2).with(b: 5), D.new(1, 2).inspect
p "frozen literal?".frozen?, :sym.to_proc.lambda?, [1, [2]].flatten, 1.then { _1 }, {a: 1}.except(:a), [1, 2, 3].take(2).sum
s = "chilled"
p s.frozen?
p Array.new(3) { it }, Hash.new(capacity: 10).size, [1, 2, 3].filter_map { it * 2 if it.odd? }, (1..3).reduce(:+), [1, 2, 3].intersect?([3]), [[1, 2], [3]].sum([])
x = [1, 2, 3, 4, 5]
case x
in [first, *, last]
  p [first, last]
end
val = 5
r = case val
    in Integer if val > 3 then :big
    in Integer then :small
    end
p r
p(if val in Integer then :int end)
puts "#{val}".then { "<#{it}>" }
p RUBY_VERSION >= "4.0", defined?(RUBY_ENGINE), "a".respond_to?(:then), Comparable.instance_methods.sort.first(3), Kernel.respond_to?(:then)
p 10.digits.sum, 3.14.floor(1), 3.14.ceil(1), 1234.5678.round(2), Integer.sqrt(17), 10.pow(20, 7), Integer.try_convert("x"), 5.ceildiv(2)
p [1, 2, 3].each_cons(2).to_a, [1, 2, 3, 4].each_entry.to_a.size, Enumerator.produce(1) { _1 * 2 }.take(5), Enumerator.product([1, 2], [3]).to_a
p "héllo".byteindex("l"), "abc".byteslice(1, 2), "a-b".tr("-", "_"), "title".center(11, "*"), "x".encoding.name, "abc".unpack1("a2"), "ab".bytes.sum
p Struct.new(:a).new(1).to_h, Set.new([1, 2, 2]).size, Set[1, 2] | Set[3], Set[1, 2].include?(2), Set[3, 1].sort, Set.new([1]).inspect
p({a: 1}.any? { |k, v| v > 0 }, {a: 1}.sum { |k, v| v }, {a: 2}.min_by { |k, v| v }, {b: 1, a: 2}.sort.first, {a: 1}.to_a.transpose, {a: 1}.filter_map { |k, v| k })
