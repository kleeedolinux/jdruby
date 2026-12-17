# compat10: Data/Struct recursion in ==/eql?/hash/inspect, Data.define on a subclass,
# Data keyword conversion, Struct#dig/each_pair/values_at/keyword_init?; Queue arguments
M = Data.define(:amount, :unit)
a = M.new(amount: 1, unit: [])
a.unit << a
b = M.new(amount: 1, unit: [])
b.unit << b
p a == a, a.eql?(a), a.inspect
anon = Class.new { self::Foo = Data.define(:a) }
p anon::Foo.new(a: "").inspect
sub = Class.new(Data) { def self.hi = :hi }
p sub.define(:x).hi
k = Object.new
def k.to_str = "amount"
p M.new(k => 2, unit: 3).amount
begin
  M.new(Object.new => 1, unit: 2)
rescue TypeError => e
  p e.class
end
S = Struct.new(:a, :b)
s = S.new(1, nil)
s.b = s
p s == s, s.hash == s.hash, s.dig(:zz, 0)
car = S.new(nil, 1)
similar = S.new(nil, 1)
car.a = car
similar.a = car
p car.eql?(similar), car.hash == similar.hash, S.new(1, 2).hash == S.new(1, 2).hash
p S.new(1, 2).each_pair.map { |x| x }
begin
  S.new(1, 2).values_at(-4..3)
rescue RangeError => e
  p e.message
end
p Struct.new(:x, keyword_init: 1).keyword_init?, Struct.new(:x).keyword_init?

q = Queue.new([1, 2])
p q.size
[-> { Queue.new(Object.new) }, -> { q.pop(true, timeout: 1) }, -> { q.pop(timeout: "1") },
 -> { Queue.new.pop(true) }, -> { SizedQueue.new(2).max = 0 }, -> { SizedQueue.new(2).max = "x" }].each do |l|
  l.call
  p :no_error
rescue StandardError => e
  p [e.class, e.message]
end
c = Queue.new
c.close
begin
  c.pop(true)
rescue ThreadError => e
  p e.message
end
