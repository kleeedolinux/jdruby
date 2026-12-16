# small core behaviours from ruby/spec (batch 3)
def t
  yield
rescue Exception => e
  [e.class, e.message[0, 60]]
end
class E3; include Enumerable; def each(*a); yield [a.size, 1]; end; end
p E3.new.to_h(1, 2), t { [1].each.to_h { [1, 2, 3] } }, t { [1].each.to_h { 5 } }
o = Object.new
def o.to_str = 1
p t { String.try_convert(o) }
q = Object.new
def q.to_str = nil
p String.try_convert(q)
p (..5).count, (1..).count, (1..3).count, ("a"..).count, (...nil).count, (..1.0).count
p t { Module.instance_method(:module_function).bind(Class.new).call }
m = Module.new { module_function :require }
p m.respond_to?(:require)
class I3
  def initialize = (@a, @b, @c = 1, 2, 3)
  private def instance_variables_to_inspect = [:@a, :@c]
end
p I3.new.inspect.sub(/0x\h+/, "X")
class I4
  def initialize = (@a = 1)
  private def instance_variables_to_inspect = {}
end
p t { I4.new.inspect }
