def grade(s)
  case s
  when 90.. then "A"
  when 80...90 then "B"
  when 70...80 then "C"
  else "F"
  end
end
p [95, 85, 75, 10, 90, 80].map { grade(_1) }
def typ(x) = case x when Integer, Float then :num when String then :str when Array, Hash then :coll else :unk end
p [1, 1.0, "s", [], {}, nil].map { typ(_1) }
v = case "hello"
    when /^h(.)/ then $1
    end
p v
lam = ->(x) { x > 5 }
p(case 7 when lam then :gt5 else :le5 end)
p(case 3 when lam then :gt5 else :le5 end)
p(case :x when :y then 1 when :x then 2 end)
r = case [1, 2]
    when [1, 2] then :eq
    end
p r
def side(n)
  $calls << n
  n
end
$calls = []
case 2
when side(1), side(2), side(3) then :hit
end
p $calls
p(case nil when nil then :nil_match end)
p(case 1 when 1.0 then :float_eq end)
p(case "a" when "a".."c" then :in_range end)
p(case 5 when Comparable then :comparable end)
x = 5
res = case
      when x < 3 then :small
      when x < 10
        :medium
      end
p res
ws = %w[x y]
p(case "y" when *ws then :in_list end)
def multi_when(v)
  case v
  when 1
  when 2 then :two
  end
end
p multi_when(1), multi_when(2), multi_when(3)
