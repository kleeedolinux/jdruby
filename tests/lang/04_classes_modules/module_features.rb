def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
module Greet
  def greet = "hi #{name}"
  def self.included(base) = (@incl ||= []) << base.name
  def self.incl = @incl
end
module Loud
  def greet = super.upcase + "!"
end
class Person
  include Greet
  prepend Loud
  attr_accessor :name
  def initialize(n) = @name = n
end
t { [Person.new("bo").greet, Person.ancestors.take(4), Greet.incl, Person.include?(Greet), Person.new("x").is_a?(Loud), Greet.instance_methods] }
module Util
  module_function
  def twice(x) = x * 2
end
t { [Util.twice(4), Util.respond_to?(:twice), Util.private_instance_methods.include?(:twice)] }
module Countable
  def self.extended(o) = o.instance_variable_set(:@count, 0)
  def bump = @count += 1
end
t { o = Object.new; o.extend(Countable); [o.bump, o.bump, o.singleton_class.include?(Countable), o.is_a?(Countable)] }
module Deep; module Inner; X = 1; class K; def self.where = Module.nesting; end; end; end
t { [Deep::Inner::X, Deep::Inner::K.where, Deep.const_get(:Inner)::X, Deep::Inner.name, Deep.constants, Deep::Inner.const_defined?(:X)] }
class Base; def self.inherited(sub) = (@subs ||= []) << sub.name; def self.subs = @subs; end
class C1 < Base; end
class C2 < Base; end
t { [Base.subs, C1.superclass, C2.instance_of?(Class), Base.subclasses.map(&:name).sort, C1.name, C1.to_s] }
class Person; def extra = :reopened; end
t { [Person.new("z").extra, Person.instance_method(:extra).owner, Person.method_defined?(:greet), Person.public_method_defined?(:initialize), Person.private_method_defined?(:initialize)] }
t { [Comparable.is_a?(Module), Comparable.class, Class.superclass, Module.superclass, Object.superclass, BasicObject.superclass] }
