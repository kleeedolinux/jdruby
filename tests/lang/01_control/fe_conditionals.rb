def c(x)
  if x > 10 then :big
  elsif x > 5 then :mid
  elsif x == 5
    :five
  else
    :small
  end
end
p [11, 7, 5, 1].map { c(_1) }
p (unless false then :u end), (if nil then 1 end), (1 if true), (1 unless true)
x = 0
x += 1 while x < 5
p x
p (x > 3 && x < 10 ? "in" : "out")
p (x.zero? ? :z : x.odd? ? :odd : :even)
y = if x == 5
  :yes
end
p y
z = (true and false) || :fallback
p z
p (nil || false), (nil && 1), (1 && 2), (false || nil), !!nil, !1
a = nil
b = a || "default"
p b
p (not true), (true unless false)
v = 3
r = case
    when v < 2 then :low
    when v < 5 then :mid
    end
p r
if (m = "abc".match(/b/))
  p m[0]
end
p (x = 3; x * 2)
val = [1, 2, 3].find { _1 > 1 } or raise "none"
p val
t = true
t &&= :set
f = false
f &&= :not_set
p t, f
def check(v) = v.nil? ? "nil" : v.empty? ? "empty" : "full"
p check(nil), check(""), check("a")
p 1.then { _1 > 0 ? :pos : :neg }
w = 5
puts "w is five" if w == 5 && !w.zero?
puts "never" unless w
if w.between?(1, 10) and w.odd?
  puts "odd in range"
end
p begin; 1; end.succ
q = while false; end
p q
p [1, nil, 2].compact.size.positive?
p (1 if false).nil?
n = 5
n -= 1 until n.even?
p n
e = [] .empty? ? :e : :ne
p e
