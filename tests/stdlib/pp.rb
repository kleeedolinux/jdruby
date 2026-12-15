require "pp"
require "prettyprint"
data = { name: "x" * 30, list: (1..30).to_a, nested: { a: [1, { b: "y" * 40 }], c: nil } }
pp data
pp [1, 2, 3]
s = PP.pp({ a: 1 }, +"")
p s
Point = Struct.new(:x, :y)
pp Point.new(1, 2)
pp (1..40).map { |i| "item#{i}" }
class Foo; def initialize; @a = 1; @b = "two"; end; end
str = Foo.new.pretty_inspect
p str.sub(/0x\h+/, "XX")
out = +""
q = PrettyPrint.new(out, 10)
q.group(1, "[", "]") { 5.times { |i| q.text i.to_s * 3; q.comma_breakable rescue (q.text(","); q.breakable) } }
q.flush
puts out
puts PrettyPrint.format(+"", 20) { |q2| q2.group(2, "(", ")") { q2.text "aaaa"; q2.breakable; q2.text "bbbbbbbbbbbbbbbbbbb" } }
