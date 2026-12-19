module C13Repeat
  def trace
    [:repeat, *super]
  end
end
class C13End
  def trace = [:end]
end
class C13Middle < C13End
  include C13Repeat
  def trace = [:middle, *super]
  class << self
    class << self
      def inherited_meta = :ok
    end
  end
end
class C13Child < C13Middle
  prepend C13Repeat
end
p C13Child.ancestors.take(5)
p C13Child.new.trace
m = C13Child.new.method(:trace)
4.times do
  p m.owner
  m = m.super_method
end
p m.nil?

module C13Inside
end
class C13Outside
  include C13Inside
end
C13Inside.prepend(C13Repeat)
C13Outside.prepend(C13Repeat)
p C13Outside.ancestors.take(5)
meta = C13Child.singleton_class
p [meta.inherited_meta, meta.is_a?(Class.singleton_class)]
p meta.singleton_class.is_a?(Class.singleton_class.singleton_class)

module C13Operator
end
Integer.prepend(C13Operator)
sum = ->(a, b) { a + b }
p sum.call(1, 2)
module C13Operator
  def +(n)
    $used_operator = true
    super(n)
  end
end
p [sum.call(3, 4), $used_operator]
