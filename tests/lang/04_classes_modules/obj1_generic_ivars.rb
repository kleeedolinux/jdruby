# obj1: instance variables on objects without an ivar word (String, Array,
# Hash, Range, Proc, Struct...) live in a side table: set/get/list/remove,
# survival across GC, dup/clone copies, many objects, frozen error.
SX = Struct.new(:x)
objs = ["str", [1, 2], {a: 1}, 1..2, proc { 1 }, SX.new(1), :sym.to_proc, 2**70, 1.5e300]
objs.each_with_index do |o, i|
  next if o.frozen?
  o.instance_variable_set(:@a, i)
  o.instance_variable_set(:@b, "v#{i}")
end
GC.start
objs.each do |o|
  next if o.frozen?
  p [o.class, o.instance_variable_get(:@a), o.instance_variable_get(:@b), o.instance_variables]
end
s = "keep"
s.instance_variable_set(:@x, [1, 2, 3])
d = s.dup
c = s.clone
p [d.instance_variable_get(:@x), c.instance_variable_get(:@x)]
p s.remove_instance_variable(:@x), s.instance_variables, s.instance_variable_defined?(:@x)
many = Array.new(3000) { |i| a = [i]; a.instance_variable_set(:@n, "n#{i}"); a }
3.times { GC.start; Array.new(20000) { "garbage" * 3 } }
p many.each_with_index.all? { |a, i| a.instance_variable_get(:@n) == "n#{i}" }
p many.sum { |a| a.instance_variables.size }
f = "frozen".freeze
begin
  f.instance_variable_set(:@z, 1)
rescue => e
  p e.class
end
class Sub < String
  def initialize(s) = (super; @tag = s.size)
  attr_reader :tag
end
x = Sub.new("abcd")
GC.start
p [x, x.tag, x.instance_variables]
