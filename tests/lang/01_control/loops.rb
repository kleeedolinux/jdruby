i = 0
while i < 3
  print i, " "
  i += 1
end
puts
until i == 0 do i -= 1 end
p i
for j in 1..3 do print j end
puts
p j
n = 0
loop do
  n += 1
  next if n == 2
  break if n > 4
  print n
end
puts
r = [1, 2, 3].each { |e| print e }
p r
p (1..10).step(3).to_a, 1.step(10, 4).to_a, 3.times.to_a, 5.downto(2).to_a, 1.upto(3).map { |q| q * 2 }
k = 0
k += 1 while k < 10
p k
begin
  k -= 3
end while k > 0
p k
w = while true do break 42 end
p w
p (while false do end)
out = []
(1..3).each do |a|
  (1..3).each do |b|
    next if b == 2
    break if b == 3 && a == 2
    out << [a, b]
  end
end
p out
p [1, 2, 3].each_with_index.map { |e, idx| e * idx }
x = 10
x -= 1 until x < 5
p x
