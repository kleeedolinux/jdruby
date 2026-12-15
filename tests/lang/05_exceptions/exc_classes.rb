def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [StandardError.new("x").message, RuntimeError.new.message, ArgumentError.new.message, Exception.new(nil).message, TypeError.new(:sym).message] }
t { [ZeroDivisionError.ancestors.take(4), KeyError.superclass, StopIteration.superclass, FrozenError.superclass, NotImplementedError.superclass, Errno::ENOENT.superclass, LoadError.superclass] }
t { begin; raise "plain"; rescue => e; [e.class, e.message, e.full_message(highlight: false).lines.first.include?("plain")]; end }
t { begin; raise ArgumentError; rescue => e; [e.class, e.message]; end }
t { begin; raise TypeError, "bad", []; rescue => e; [e.message, e.backtrace]; end }
t { begin; {}.fetch(:k); rescue KeyError => e; [e.message, e.key, e.receiver]; end }
t { begin; nil.foo; rescue NoMethodError => e; [e.message, e.name, e.receiver, e.args]; end }
t { begin; xyz; rescue NameError => e; [e.class, e.name, e.message]; end }
t { begin; Integer("z"); rescue => e; [e.class, e.message]; end }
t { begin; [].fetch(3); rescue IndexError => e; e.message; end }
t { begin; "a".freeze << "b"; rescue => e; [e.class, e.message, e.receiver]; end }
t { begin; raise IOError; rescue => e; e.inspect; end }
t { [RuntimeError.new("a").inspect, StandardError.new("multi\nline").inspect, Exception.new.inspect, (RuntimeError.new("x") == RuntimeError.new("x"))] }
t { e = RuntimeError.new("orig"); e2 = e.exception("new"); [e.message, e2.message, e2.class, e.equal?(e.exception)] }
class MyErr < StandardError
  def initialize(msg = "custom default") = super
end
t { begin; raise MyErr; rescue MyErr => e; [e.message, e.is_a?(StandardError)]; end }
t { begin; raise MyErr, "given"; rescue => e; e.message; end }
