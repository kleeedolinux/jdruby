A1 = 1
module Outer
  A1 = 2
  B = A1 + 1
  module Inner
    p A1, B, ::A1, Outer::A1
    C = :inner
  end
  class Klass
    def get = [A1, B, Inner::C]
  end
end
p Outer::Klass.new.get, Outer::Inner::C
Outer::NEW = 5
p Outer::NEW, Outer.const_get(:NEW), Outer.constants.sort
X1, X2 = 10, 20
p X1, X2
Outer::P1, Outer::P2 = :a, :b
p Outer::P1, Outer::P2
class Outer::Klass
  p((A1 rescue :err), Module.nesting)
end
module Outer
  class Klass
    p A1, Module.nesting
  end
end
p defined?(Outer::Missing)
begin
  Outer::Missing
rescue NameError => e
  p e.message, e.name
end
class Object
  def self.const_missing(n) = n == :Auto ? :auto_value : super
end
p Auto
FROZEN = "s".freeze
p FROZEN.frozen?
module Meth
  def self.const_in = Q
  Q = :q
end
p Meth.const_in
klass = Class.new { const_set(:DYN, 1) }
p klass::DYN
p Comparable.instance_of?(Module), Outer::Klass.name, Outer::Inner.name
Z = [1, 2].freeze
p Z.frozen?
v = Outer
p v::B
def cm = Outer::B
p cm
