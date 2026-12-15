class N
  attr_accessor :x, :n
  def initialize(x = 1, n = nil) = (@x, @n = x, n)
  def [](i) = i * 10
  def call_me(a) = a + x
end
a = N.new(1, N.new(2))
b = nil
p a&.x, b&.x, a&.n&.x, a&.n&.n&.x, b&.x&.foo
p b&.call_me(raise("not evaluated")), a&.call_me(5)
a&.x = 9
b&.x = 9
p a.x
a&.x += 1
b&.x += 1
p a.x
a&.x ||= 100
p a.x
c = N.new(nil)
c&.x ||= 5
p c.x
p b&.then { 1 }, a&.then { 2 }
p [1, nil, 3].map { _1&.succ }
count = 0
f = -> { count += 1; nil }
f.()&.foo
p count
p false&.to_s, nil.to_a, b.to_s
h = { k: { j: 1 } }
p h[:k]&.[](:j), h[:z]&.[](:j), h.dig(:k, :j)
p a&.n&.call_me(1)
