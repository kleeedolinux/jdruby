module Greet
  def greet = "hi from #{self.class} via Greet"
  def who = "Greet"
end
module Loud
  def greet = super.upcase + "!"
  def who = "Loud>" + super
end
module Pre
  def who = "Pre>" + super
end
class Base
  def who = "Base"
end
class Person < Base
  include Greet
  include Loud
  prepend Pre
  def who = "Person>" + super
end
pn = Person.new
p pn.greet, pn.who, Person.ancestors - Object.ancestors, Person.include?(Greet), pn.is_a?(Loud)
module Util
  PI2 = 6.28
  def self.helper = :h
  module_function
  def twice(x) = x * 2
end
p Util.helper, Util.twice(2), Util::PI2
module Countable
  def self.included(base)
    base.extend(ClassMethods)
  end
  module ClassMethods
    def instances = (@instances ||= 0)
    def track = (@instances = instances + 1)
  end
end
class Widget
  include Countable
  def initialize = self.class.track
end
Widget.new; Widget.new
p Widget.instances
o = Object.new
o.extend(Greet)
p o.greet, o.singleton_class.include?(Greet)
class Meta
  def method_missing(name, *args)
    if name.to_s.start_with?("get_")
      "got #{name.to_s.sub('get_', '')} #{args}"
    else
      super
    end
  end
  def respond_to_missing?(n, priv = false) = n.to_s.start_with?("get_") || super
end
m = Meta.new
p m.get_x(1), m.respond_to?(:get_y), m.respond_to?(:other)
begin
  m.other
rescue NoMethodError => e
  puts e.message
end
class Outer
  X = 1
  class Inner
    def x = X
  end
  module Deep; Y = X + 1; end
end
p Outer::Inner.new.x, Outer::Deep::Y, Outer.constants.sort, Outer::Inner.name
p Comparable.instance_of?(Module), Person.instance_methods(false), Greet.instance_methods.sort
class Person
  alias_method :old_greet, :greet
  alias hello greet
  def greet = "new " + old_greet
end
p pn.greet, pn.hello
