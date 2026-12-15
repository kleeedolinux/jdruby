class Base
  attr_reader :n
  def initialize(n) = @n = n
  def self.create(*a) = new(*a)
  class << self
    def meta = :meta
    attr_accessor :config
  end
  def <=>(o) = n <=> o.n
  include Comparable
  def to_s = "Base(#{n})"
end
class Derived < Base
  def initialize(n, m)
    super(n)
    @m = m
  end
  def sum = n + @m
end
Base.config = :cfg
p Base.create(1).n, Base.meta, Base.config, Derived.new(1, 2).sum, Derived.superclass, Derived.ancestors.take(3)
p Base.new(1) < Base.new(2), [Base.new(3), Base.new(1)].min.n, Base.new(2).clamp(Base.new(1), Base.new(3)).n
p "#{Base.new(5)}"
Anon = Class.new(Base) do
  def extra = :extra
end
p Anon.new(1).extra, Anon.name, Anon.superclass
module Greeting
  def greet = "hello from #{self.class}"
  def self.included(base) = base.extend(ClassMethods)
  module ClassMethods
    def cm = :class_method
  end
end
class Person
  include Greeting
end
p Person.new.greet, Person.cm, Person.include?(Greeting)
class Reopen; def a = 1; end
class Reopen; def b = 2; end
p Reopen.new.a + Reopen.new.b
s = Struct.new(:x, :y) do
  def dist = Math.sqrt(x * x + y * y)
end
p s.new(3, 4).dist, s.new(1, 2).to_a, s.new(1) == s.new(1, nil)
P3 = Struct.new(:a, :b, keyword_init: true)
p P3.new(a: 1, b: 2).b
D = Data.define(:w, :h) do
  def area = w * h
end
d = D.new(w: 2, h: 3)
p d.area, d.with(h: 10).area, d, D.new(1, 2).h
begin
  D.new(1)
rescue ArgumentError => e
  p e.message
end
obj = Object.new
def obj.single = :singleton_def
p obj.single, obj.singleton_methods
class Base
  protected def guarded = :g
  def peek(o) = o.guarded
end
p Base.new(1).peek(Base.new(2))
p Base.instance_method(:peek).owner, Derived.method_defined?(:sum), Base.respond_to?(:meta)
class Counter
  @count = 0
  class << self
    attr_reader :count
    def inc = @count += 1
  end
end
Counter.inc; Counter.inc
p Counter.count
class WithConst
  LIMIT = 3
  def lim = LIMIT
  def self.lim = self::LIMIT
end
p WithConst.new.lim, WithConst.lim, WithConst::LIMIT
p Integer.ancestors.include?(Comparable), 3.frozen?, :a.frozen?, nil.frozen?
class Object; def try_me = :monkey; end
p 5.try_me
p Class.new.new.class.name, Module.new.to_s.start_with?("#<Module")
x = class Foo; 42; end
p x
p (module Bar; :mod_val; end)
