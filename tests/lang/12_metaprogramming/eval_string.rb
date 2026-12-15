def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
class K; end
K.class_eval("def hi = :hi; X = 5")
t { [K.new.hi, K::X, K.instance_methods(false)] }
o = Object.new
o.instance_eval("@v = 3; def sm = @v * 2")
t { [o.sm, o.instance_variable_get(:@v), o.singleton_methods] }
t { [eval("1 + 2"), eval("[self.class, __FILE__]")[0], eval("'str' * 2"), instance_eval("self").class] }
t { K.class_eval("self") }
t { o.instance_eval("self").equal?(o) }
begin; eval("1 +"); rescue SyntaxError => e; p e.class; end
t { eval("raise ArgumentError, 'from eval'") }
String.class_eval("def shout = upcase + '!'")
t { "hey".shout }
m = Module.new; m.module_eval("def self.mm = :mm; def im = :im")
t { [m.mm, Class.new { include m }.new.im] }
t { [K.class_eval { self }, 5.instance_eval { self + 1 }, "x".instance_exec(2) { |n| self * n }, K.class_exec(:z) { |s| s }] }
