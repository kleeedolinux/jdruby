class A
  def m(a, b = 2, *r, k: 0, &blk) = [:A, a, b, r, k, blk&.call]
  def n(x) = [:An, x]
  def z = [:Az]
  def self.cm(x) = [:Acm, x]
end
class B < A
  def m(a, b = 5, *r, k: 1, &blk)
    a = a * 10
    [super, super(0), super(a), super(a, &nil), super(1, 2, 3, k: 9) { :explicit }]
  end
  def n(x)
    [1].map { super }.first
  end
  def z = [super, :B]
  def self.cm(x) = super(x + 1)
end
p B.new.m(1) { :blk }
p B.new.m(1, 2, 3, k: 4)
p B.new.n(7), B.new.z, B.cm(1)
module Mx
  def hi = [:Mx, (defined?(super) ? super : nil)]
end
class C
  def hi = :C
end
class D < C
  include Mx
  def hi = [:D, super]
end
p D.new.hi
module Pre
  def hi = [:Pre, super]
end
class D; prepend Pre; end
p D.new.hi
class E < A
  define_method(:n) { |x| [:E, super(x)] }
end
p E.new.n(3)
class F < A
  def m(*, **, &) = super
end
p F.new.m(1, 2, 3, k: 4) { :fb }
class G < A
  def m(...) = super(...)
end
p G.new.m(8, k: 1)
class H < A
  def initialize(*) = super()
  def m(a, *) = super
end
p H.new.m(1, 2, 3)
class Basic
  def method_missing(name, *args) = name == :dyn ? [:mm, args] : super
  def respond_to_missing?(n, p = false) = n == :dyn || super
end
p Basic.new.dyn(1), Basic.new.respond_to?(:dyn), Basic.new.respond_to?(:other)
begin
  Basic.new.other
rescue NoMethodError => e
  p e.name
end
class Sup0
  def initialize(a, b) = (@a, @b = a, b)
  attr_reader :a, :b
end
class Sup1 < Sup0
  def initialize(a, b)
    b += 1
    super
  end
end
s = Sup1.new(1, 2)
p [s.a, s.b]
