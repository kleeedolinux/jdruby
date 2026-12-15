class Acc
  def initialize = @n = 0
  def add(x) = @n += x
  def n = @n
end
a = Acc.new
i = 0
while i < 30_000_000
  a.add(i & 3)
  i += 1
end
p a.n
