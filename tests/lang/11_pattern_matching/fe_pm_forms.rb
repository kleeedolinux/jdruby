def m(v)
  case v
  in Integer | Float => num if num.zero? then :zero
  in 1.. then :positive
  in ...0 then :negative
  in "" then :empty_str
  in /^\d+$/ then :digits
  in String => s then [:str, s.size]
  in [] then :empty_arr
  in [_] then :one
  in [Integer => a, *] if a > 100 then :big_head
  in [x, [y, *rest]] then [:nested, x, y, rest]
  in [*, 0, *] then :has_zero
  in {type: :pt, x: Integer => x, y: Integer => y} then [:pt, x, y]
  in {name: String => nm, **nil} then [:only_name, nm]
  in {name:, **rest} then [:name_plus, name, rest]
  in {} then :empty_hash
  in Symbol | nil then :sym_or_nil
  in ^$pinned then :pinned_global
  else :other
  end
end
$pinned = 3.5
vals = [0, 0.0, 5, -3, "", "123", "abc", [], [1], [200, 1], [1, [2, 3, 4]], [5, 0, 6], [1, 2, 3],
        {type: :pt, x: 1, y: 2}, {name: "n"}, {name: "n", a: 1}, {}, :s, nil, 3.5, true]
vals.each { p m(_1) }
x = 5
case 5
in ^x then p :pinned_local
end
case {v: 6}
in {v: ^(x + 1)} then p :pinned_expr
end
h = {status: 200, body: "ok"}
if h in {status: 200..299 => code}
  p [:success, code]
end
p((1 in Integer), ("s" in Integer))
arr = [1, [2, [3, [4]]]]
arr => [a, [b, [c, [d]]]]
p [a, b, c, d]
case [1, 2, 3, 4, 5]
in [first, *, last] then p [first, last]
end
case {k: [1, {z: 2}]}
in {k: [_, {z:}]} then p z
end
Point = Struct.new(:x, :y)
case Point.new(1, 2)
in Point[x, y] then p [:struct_arr, x, y]
end
case Point.new(1, 2)
in Point(x:, y:) then p [:struct_hash, x, y]
end
result = case 7
         in Integer => n unless n.even? then "odd #{n}"
         end
p result
case [1, "a", :b]
in [Integer, String, Symbol] => all then p all
end
data = {user: {roles: [:admin, :dev]}}
case data
in {user: {roles: [*, :admin, *]}} then p :is_admin
end
v = [1, 2]
case v
in [Integer => q, Integer => w] if q < w
  p :ascending
end
case 5
in Integer | String => any then p any
end
in_val = {a: nil}
case in_val
in {a: nil} then p :nil_value_matches
end
case {a: 1}
in {a: 1, b: nil} then p :wrong
in {a: 1} then p :right
end
