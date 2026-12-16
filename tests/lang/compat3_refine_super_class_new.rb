# super from a method of a Class.new(P) subclass, in a file with a top-level `using`
class P0
  def m(x) = "P0#m(#{x})"
  def method_missing(n, *a) = "MM:#{n}"
  def respond_to_missing?(*) = true
end
module R3
  refine String do
    def c3_shout = upcase + "!"
  end
  refine P0 do
    def r(x) = "R3#r(#{x})"
    def m(x) = "R3#m:" + super
  end
end
using R3
class P3
  def m(x) = "P3#m(#{x})"
  def k(a:, b: 2) = [a, b]
end
C3 = Class.new(P3) do
  def m(x) = "C3:" + super
  def k(a:, b: 3) = super
end
p C3.new.m(1), C3.new.k(a: 1)
D3 = Class.new(C3) { define_method(:m) { |x| "D3:" + super(x) } }
p D3.new.m(2), "hi".c3_shout
E3 = Class.new(P0) do
  def m(x) = "E3:" + super
  def r(x) = "E3r:" + super
  def q = super
end
p E3.new.m(1), E3.new.r(2), E3.new.q
class F3 < P0
  def m(x) = "F3:" + super
  def r(x) = "F3r:" + super
end
p F3.new.m(1), F3.new.r(2), P0.new.m(3)
