p [1, 2, 3].each { break }
p [1, 2, 3].each { break 1, 2 }
p [1, 2, 3].map { next }
p [1, 2, 3].map { next 1, 2 }
p (while true; break; end)
p (while true; break 1, 2; end)
i = 0
p (until i > 2; i += 1; end)
r = [1, 2, 3].each_with_index.map do |x, idx|
  next :skip if idx == 1
  x * 10
end
p r
def fin = [1, 2].each { |x| break x if x > 5 }
p fin
v = loop do
  i += 1
  break i * 100 if i > 5
end
p v
res = [[1, 2], [3, 4]].map do |row|
  row.each do |c|
    break :inner if c == 3
  end
end
p res
def count_with_redo
  tries = 0
  out = []
  [1, 2].each do |x|
    tries += 1
    redo if tries == 2
    out << [x, tries]
  end
  out
end
p count_with_redo
out = []
(1..3).each do |a|
  (1..3).each do |b|
    next if b == 2
    break if b == 3
    out << [a, b]
  end
end
p out
def deep_break
  [1, 2].each do |a|
    [3, 4].each do |b|
      return [a, b] if b == 4
    end
  end
end
p deep_break
x = [1, 2, 3].each_slice(2).map { |s| break s if s.size == 1; s.sum }
p x
w = 0
begin
  w += 1
  next if w < 3 rescue nil
end while w < 3
p w
pr = proc { next 42; 0 }
p pr.call
la = -> { break 7 } rescue nil
p((la.call rescue :lje))
p [1, 2, 3].find { |q| break :found_break if q == 2 }
t = 0
while t < 10
  t += 1
  next if t.odd?
  break if t > 6
end
p t
for k in [1, 2, 3]
  break if k == 2
end
p k
p (for e in []; end)
p((1..3).each { })
