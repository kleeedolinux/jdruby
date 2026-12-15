def desc(x)
  case x
  in Integer => n if n > 100 then "big int #{n}"
  in Integer | Float => n then "num #{n}"
  in [] then "empty"
  in [1, *rest] then "starts with 1, rest #{rest}"
  in [Integer => a, [b, *]] then "nested #{a} #{b}"
  in {name: String => name, age: Integer => age} then "person #{name} #{age}"
  in {type: :circle, r:} then "circle #{r}"
  in String => s unless s.empty? then "str #{s}"
  in nil then "nil"
  in [*, :needle, *post] then "found needle before #{post}"
  else "other"
  end
end
[5, 500, 2.5, [], [1, 2, 3], [7, [8, 9]], {name: "Al", age: 3, extra: 1}, {type: :circle, r: 2}, "hi", "", nil, [0, :needle, 1], :sym].each { |v| puts desc(v) }
config = {db: {user: "admin", pass: "x", ports: [1, 2]}}
config => {db: {user:, ports: [first_port, *]}}
p user, first_port
p((1 in Integer), ("x" in Integer), ({a: 1} in {a: Integer}), ([1, 2] in [_, _]), ([1, 2] in [_]), (5 in 1..9), (5 in ..3))
x = 5
case 5
in ^x then puts "pinned"
end
case {status: "ok", items: [1, 2]}
in {status: "ok", items: [_, _] => items} then p items
end
begin
  case 99
  in String then 1
  end
rescue NoMatchingPatternError => e
  puts "#{e.class}: #{e.message}"
end
begin
  {a: 1} => {b:}
rescue NoMatchingPatternKeyError => e
  puts "#{e.class}: #{e.message}"
end
Point = Struct.new(:x, :y)
case Point.new(1, 2)
in [x, y] then p [:arr, x, y]
end
case Point.new(1, 2)
in {x:, y:} then p [:hash, x, y]
end
case Point.new(1, 2)
in Point(x:, y: 2) then p [:const, x]
end
class Vec
  attr_reader :a, :b
  def initialize(a, b) = (@a, @b = a, b)
  def deconstruct = [a, b]
  def deconstruct_keys(keys) = {a:, b:}
end
case Vec.new(3, 4)
in Vec[a, b] then p a + b
end
case {k: 1, rest1: 2, rest2: 3}
in {k:, **rest} then p rest
end
case {k: 1}
in {k:, **nil} then p :exact
end
result = case [1, [2, 3]]
         in [a, [b, c]] then a + b + c
         end
p result
in_arr = [[:ok, 1], [:err, "bad"], [:ok, 3]].map do |r|
  case r
  in [:ok, v] then v
  in [:err, m] then m.upcase
  end
end
p in_arr
case 7
in Integer | Float => num if num.odd? then p :odd_num
end
case ["a", 1]
in [String, Integer] | [Integer, String] then p :pair
end
val = {name: "x", tags: ["a", "b"]}
if val in {tags: [*, "b", *]}
  puts "has b"
end
