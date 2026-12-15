# Operators redefined while a specialised loop is running must take effect
# at once (the loop guards the redefinition flags).

def hot(n)
  i = 0
  s = 0.0
  while i < n
    s = s + 1.5
    if i == 5
      Float.class_eval do
        alias_method :orig_plus, :+
        def +(o) = orig_plus(o).orig_plus(100.0)
      end
    end
    i += 1
  end
  s
end
p hot(10)
class Float
  alias_method :+, :orig_plus
end
p 1.5 + 1.5

def ihot(n)
  i = 0
  t = 0
  while i < n
    t = t + i
    Integer.class_eval { def -(o) = 42 } if i == 3
    i += 1
  end
  [t, 10 - 3]
end
p ihot(6)

class Pt
  attr_reader :x
  def initialize(x) = @x = x
end
def attrs(pts)
  s = 0
  pts.each_with_index do |pt, k|
    s += pt.x
    Pt.class_eval { def x = 1000 } if k == 1
  end
  s
end
p attrs([Pt.new(1), Pt.new(2), Pt.new(3), Pt.new(4)])

module Math
  def self.sqrt(x) = -1
end
def r2(n)
  i = 0
  a = []
  while i < n
    a << Math.sqrt(4.0)
    i += 1
  end
  a
end
p r2(2)
