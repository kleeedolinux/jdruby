def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
t(1) { [1.0.coerce("2.5"), 1.2.coerce(1), 1.0.coerce(3.14)] }
t(2) { 1.0.coerce("x") }
t(3) { c = (-8.0) ** (1.0 / 3); [c.class, c.real.round(5), c.imag.round(5)] }
t(4) { c = (-8.0) ** Rational(1, 3); [c.class, c.real.round(5), c.imag.round(5)] }
t(5) { [(-8.0) ** 2, (-8.0) ** -1, 8.0 ** 0.5, (-0.0) ** 0.5, (-8.0) ** Float::INFINITY] }
t(6) { [(0..1).hash == (0..1).hash, (0..10).hash == (0...10).hash, ("a".."b").hash == ("a"..."b").hash] }
t(7) { [(1.0..16.0).size, (1..16.0).size] }
t(8) { (1.0...16.0).size }
C12Car = Struct.new(:make, :model)
class C12Honda < C12Car
  def initialize(*args)
    self.make = "Honda"
    super(*args)
  end
end
t(9) { [C12Honda.new.make, C12Honda.new("x").make, C12Honda.new("x", "y").to_a] }
C12K = Struct.new(:a, :b, keyword_init: true)
class C12K2 < C12K
  def initialize(**kw); self.b = 5; super; end
end
t(10) { C12K2.new(a: 1).to_a }
t(11) { [Errno.constants.size, SystemCallError.new(Errno.constants.size).class, SystemCallError.new(-1).class, SystemCallError.new(2**24).class] }
t(12) { [Errno::EBADE::Errno, Errno::EHWPOISON::Errno, Errno::EAUTH::Errno, SystemCallError.new(52).class, Errno::EUCLEAN.new.message] }
t(13) { Errno.constants.sort.first(5) }
