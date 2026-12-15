def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class Tracker
  @log = []
  class << self; attr_reader :log; end
  def self.method_added(m) = @log << m
  def a = 1
  def b = 2
end
t { Tracker.log }
module Plugin; def self.included(b) = b.extend(ClassMethods); module ClassMethods; def plugged? = true; end; end
class Host; include Plugin; end
t { [Host.plugged?, Host.singleton_class.include?(Plugin::ClassMethods)] }
class Dyn; %w[x y z].each_with_index { |n, i| define_method("get_#{n}") { i } }; end
t { [Dyn.new.get_x, Dyn.new.get_z, Dyn.instance_methods(false).sort] }
class Dyn; [:p, :q].each { |n| attr_accessor n }; end
t { d = Dyn.new; d.p = 1; d.q = 2; [d.p + d.q, d.instance_variables] }
class Ghost; def method_missing(n, *a, &b) = n.end_with?("?") ? false : super; def respond_to_missing?(n, ip = false) = n.end_with?("?") || super; end
t { [Ghost.new.anything?, Ghost.new.respond_to?(:x?), Ghost.new.respond_to?(:x)] }
t { Ghost.new.boom }
t { o = Object.new; def o.to_str = "ostr"; ["x" + o, File.join("a", o)] }
t { o = Object.new; def o.coerce(n) = [n, 10]; [5 + o, 5 * o] }
t { [1.send(:+, 2), "s".public_send(:upcase), [3, 1].send(:sort), Kernel.send(:format, "%d", 5), 5.respond_to?(:+)] }
t { k = Class.new { define_method(:initialize) { |v| @v = v }; define_method(:v) { @v } }; [k.new(4).v, k.instance_method(:initialize).arity] }
t { [Object.new.singleton_class.ancestors.first.inspect.start_with?("#<Class:"), Comparable.instance_method(:between?).owner, Integer.method_defined?(:times)] }
