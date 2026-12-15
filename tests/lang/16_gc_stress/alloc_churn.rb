class Node
  attr_accessor :val, :nxt
  def initialize(v, n) = (@val, @nxt = v, n)
end
sum = 0
200.times do |round|
  head = nil
  2000.times { |i| head = Node.new(i + round, head) }
  n = head
  while n
    sum += n.val
    n = n.nxt
  end
end
p sum
keep = []
strs = 0
100_000.times do |i|
  s = "item-#{i}" * 3
  strs += s.size
  keep << s if i % 1000 == 0
  h = {i => [i, i.to_s, i.to_f]}
  sum += h[i][0]
end
p strs, keep.size, keep.last, sum
arr = Array.new(1000) { |i| [i] * 10 }
50.times { arr = arr.map { |a| a.map { |x| x + 1 } } }
p arr.flatten.sum
tree = ->(d) { d == 0 ? nil : [tree.(d - 1), tree.(d - 1)] }
count = ->(t) { t ? 1 + count.(t[0]) + count.(t[1]) : 0 }
p 6.times.sum { count.(tree.(14)) }
h = {}
200_000.times { |i| h[i % 5000] = "v#{i}" }
p h.size, h[4999], h.values.map(&:size).sum
GC.start
p GC.count.class, GC.stat.class, ObjectSpace.count_objects.class
