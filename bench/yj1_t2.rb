def g(a, b)
  a + b
end

def loop_sum(n)
  i = 0
  s = 0
  while i < n
    s += i
    i += 1
  end
  s
end

acc = 0
2000.times do |i|
  acc = g(acc, i.even? ? 1 : 0.5)
end
p acc
p 50.times.map { loop_sum(100) }.sum
lines = 0
tp = TracePoint.new(:line) { lines += 1 }
tp.enable { loop_sum(3) }
p lines > 0
p loop_sum(10)
class Integer
  alias old_plus +
  def +(o) = 42
end
p loop_sum(3), g(1, 2)
class Integer
  alias + old_plus
end
p loop_sum(5)
