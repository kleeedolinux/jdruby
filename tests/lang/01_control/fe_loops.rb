r = while true do break 5 end
p r
r = until false do break end
p r
i = 0
r = while i < 3 do i += 1 end
p r, i
p [1, 2, 3].each { |x| break x * 10 if x == 2 }
p [1, 2, 3].map { |x| next x * 2 if x.odd?; 0 }
p (1..Float::INFINITY).each { |x| break x if x * x > 50 }
cnt = 0
r = [1, 2].each do |x|
  cnt += 1
  redo if cnt == 1
end
p r, cnt
i = 0
begin
  i += 1
end while i < 0
p i
i = 10
i -= 1 until i < 5
p i
out = []
for a, b in [[1, 2], [3, 4]]
  out << a + b
end
p out, a, b
for k in 1..3 do next if k == 2; out << k end
p out, k
r = loop do break :done end
p r
e = [1, 2, 3].each
r = loop { e.next }
p r
p 3.times.map { _1 * 2 }, [1, 2].map { it + 1 }, [[1, 2]].map { _1 + _2 }
x = [1, 2, 3].each_with_index.select { |v, i| i > 0 }
p x
n = 0
1.step(10, 3) { n += _1 }
p n
res = [1, 2, 3, 4].each_slice(2).map { |a, b| a * b }
p res
def gen
  return to_enum(:gen) unless block_given?
  yield 1
  yield 2
end
p gen.to_a, gen { |v| break v + 100 }
lbl = catch(:found) do
  [[1, 2], [3, 4]].each { |row| row.each { |v| throw :found, v if v == 3 } }
  nil
end
p lbl
p (1..3).inject { |s, v| s + v }, (1..3).sum { _1 * 2 }
i = 0
while i < 5
  i += 1
  next if i.even?
  print i
end
puts
z = begin
  10
ensure
  20
end
p z
