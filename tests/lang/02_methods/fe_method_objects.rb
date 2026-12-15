class MO
  def a(x, y = 1, *z, k:, o: 2, **r, &b) = nil
  def b = :b
  def self.c = :c
end
m = MO.new.method(:a)
p m.arity, m.name, m.owner, m.receiver.class, MO.new.method(:b).call, MO.method(:c).call
um = MO.instance_method(:b)
p um.class, um.bind(MO.new).call, um.bind_call(MO.new)
p [1, 2, 3].map(&2.method(:*)), %w[a b].each_with_index.map(&->(s, i) { s * (i + 1) })
add = 10.method(:+)
p add.to_proc.call(5), add.unbind.bind(1).call(1), add.arity
compose = (method(:p) >> method(:Array))
def double(x) = x * 2
def inc(x) = x + 1
f = method(:double) >> method(:inc)
g = method(:double) << method(:inc)
p f.(3), g.(3), method(:double).curry.(4)
p [1, 2].map(&method(:double))
p method(:double).source_location.class, method(:double).super_method
class MOS < MO
  def b = [:sub, super]
end
p MOS.new.method(:b).super_method.call, MOS.new.b
p MO.instance_methods(false).sort, MO.singleton_methods, MOS.instance_method(:b).owner
p 5.respond_to?(:+), 5.method(:+).owner, nil.method(:to_a).call
mm = [3, 1, 2].method(:sort)
p mm.call, mm.receiver
def kw_only(a:, b: 1) = [a, b]
p method(:kw_only).arity, method(:kw_only).call(a: 0)
pr = method(:double).to_proc
p pr.lambda?, pr.arity, pr.(21)
p :sym.to_proc.arity, :upcase.to_proc.lambda?
