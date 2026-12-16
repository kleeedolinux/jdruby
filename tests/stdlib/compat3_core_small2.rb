# small core behaviours from ruby/spec (batch 2)
def t
  r = yield
  r.is_a?(Exception) ? r.class : r
rescue Exception => e
  e.class
end
o = Object.new
def o.respond_to?(m, p = false) = m == :to_ary || super
def o.==(x) = x == [1]
p t { [1] == o }
p [4, 5, 6, 7].each_with_object([]).size
class Y3; include Enumerable; def each; yield 1, 2; yield 3; end; end
p Y3.new.count([1, 2]), Y3.new.count(3)
h = Object.new
def h.to_int = 7
e = Object.new
def e.hash = h_val
e.define_singleton_method(:hash) { h }
p t { [e].hash == [e].hash }
ih = {}.compare_by_identity
p Hash[ih].compare_by_identity?
p (2**64) == (2**64).to_f, (2**64 + 1) == (2**64).to_f, (2**64 + 1) == (2**64 + 1).to_f
p t { [1, 2].max_by(-1) { |x| x } }, t { [1, 2].min_by(-1) { |x| x } }, t { [1, 2].max(-1) }, t { [1, 2].min(-1) }
a = [1, 2, 3, 4]
begin
  a.delete_if { |x| raise "x" if x == 3; x == 2 }
rescue
end
p a
en = Enumerator.new { |y| y << 1 }
en.freeze
p t { en.send(:initialize) { |y| y << 2 } }
p Enumerator::Lazy.instance_method(:find_all) == Enumerator::Lazy.instance_method(:select)
p Float.instance_method(:modulo) == Float.instance_method(:%)
p t { 1.0.modulo(0) }, t { 1.0.divmod(0) }, t { 1.0 % 0 }, t { 1.0 % 0.0 }, t { 1 % 0.0 }, 5.0 % 3
p t { 3.gcd(1.5) }, t { 3.lcm("a") }, t { 3.gcdlcm(nil) }
x = Object.new
def x.to_hash = 1
p t { Hash.try_convert(x) }
y = Object.new
def y.to_hash = nil
p t { Hash.try_convert(y) }
