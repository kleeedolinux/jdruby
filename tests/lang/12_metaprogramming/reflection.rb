def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class R1; attr_accessor :a, :b; def initialize = (@a, @b = 1, 2); def self.cm = :cm; CONST = 5; @@cv = 3; end
t { r = R1.new; [r.instance_variables, r.instance_variable_get(:@a), r.instance_variable_set(:@c, 9), r.instance_variables, r.instance_variable_defined?(:@c)] }
t { [R1.instance_methods(false).sort, R1.singleton_methods, R1.constants, R1.const_get(:CONST), R1.class_variables, R1.class_variable_get(:@@cv), R1.class_variable_defined?(:@@cv)] }
t { [r.respond_to?(:a=), r.public_methods(false).sort.first(4), R1.method_defined?(:a), R1.instance_method(:a).arity, r.method(:b=).arity] }
t { [r.send(:a=, 7), r.a, r.public_send(:b), r.__send__(:a), r.then { _1.a + 1 }, r.tap { _1.a = 0 }.a] }
R1.define_method(:dm) { |x = 2| x * a }
R1.class_eval { def ce = :ce }
R1.send(:define_method, :dm2, R1.instance_method(:ce))
t { [r.dm, r.dm(5), r.ce, r.dm2, R1.instance_method(:dm).arity] }
class R1; def method_missing(n, *a) = n.to_s.start_with?("dyn_") ? [n, a] : super; def respond_to_missing?(n, p = false) = n.to_s.start_with?("dyn_") || super; end
t { [r.dyn_x(1, 2), r.respond_to?(:dyn_q), r.respond_to?(:other), r.method(:dyn_z).call(3)] }
t { r.unknown_thing }
o = Object.new; o.define_singleton_method(:hi) { :hello }; class << o; def bye = :bye; end
t { [o.hi, o.bye, o.singleton_methods.sort, o.singleton_class.instance_methods(false).sort] }
t { [R1.instance_variable_get(:@nope), R1.name, R1.class, R1.singleton_class, R1.singleton_class?, R1.singleton_class.singleton_class?] }
t { k = Class.new(R1) { def extra = :x }; [k.new.extra, k.superclass, k.name, k.new.a] }
Named = Class.new; [Named.name, Named.new.class.to_s]
t { [Object.const_defined?(:R1), Object.const_get("R1::CONST"), Kernel.const_defined?(:String), R1.const_source_location(:CONST).class] }
t { R1.const_get(:Missing) }
t { [1.frozen?, "lit".frozen?, :s.frozen?, nil.frozen?, Object.new.frozen?, [].freeze.frozen?, r.freeze.frozen?, r.dup.frozen?, r.clone.frozen?] }
