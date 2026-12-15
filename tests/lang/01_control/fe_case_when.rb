def k(x)
  case x
  when 1, 2 then :small
  when 3..5 then :mid
  when Integer then :int
  when /^a/, "zz" then :str
  when String, Symbol then :strsym
  when ->(v) { v.respond_to?(:each) } then :enum
  when nil then :nil
  else :other
  end
end
p [1, 4, 99, "abc", "zz", "q", :s, [1], nil, 1.5].map { k(_1) }
def noval(x)
  case
  when x > 10 then :big
  when x.zero? then :zero
  end
end
p noval(11), noval(0), noval(3)
arr = [3, 4]
p(case 4 when *arr then :in_splat else :no end)
p(case 9 when 1, *arr, 9 then :mixed end)
r = case "x" when "y" then 1 end
p r
v = case 5
    in Integer => n if n > 3
      :pm
    end
p v
class Matcher
  def ===(o) = o == :magic
end
p(case :magic when Matcher.new then :matched end)
s = case 2
    when 1
      "one"
    when 2
      t = "two"
      t * 2
    end
p s
x = 7
y = case
    when x < 5 then :lt
    else :ge
    end
p y
case [1, 2]
when Array then p :array
end
p(case 1.0 when 1 then :int_eq end)
p(case "1" when 1 then :no else :str end)
