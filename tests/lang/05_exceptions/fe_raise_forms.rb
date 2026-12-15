def t
  yield
rescue Exception => e
  [e.class, e.message]
end
p t { raise "" }
p t { raise "msg" }
p t { raise ArgumentError }
p t { raise ArgumentError, "with msg" }
p t { raise ArgumentError.new("obj") }
p t { raise TypeError.new("t"), "override" rescue p $! }
p t { fail "failed" }
p t { raise Class.new(StandardError), "anon" }.last
p t { raise IOError.exception("exc") }
class WithMsg < StandardError
  def message = "custom message"
end
p t { raise WithMsg }
p t { raise 1 rescue raise TypeError, "exception class/object expected" }
p t { Integer("x") }
p t { [].fetch(1) }
p t { :s.unknown }
p t { 1 / 0 }
p t { raise NotImplementedError }
p t { exit } rescue p :exit
p t { throw :x }
p t { raise StopIteration }
p t { loop { raise StopIteration }; :after_loop }
p t { obj = Object.new; def obj.to_str = 1; "a" + obj }
p t { nil + 1 }
p t { undefined_local_xyz }
p t { Foo::Bar }
p t { def kw(a:) = a; kw }
p t { [1, 2].first(-1) }
p t { "abc".freeze << "d" }
p t { raise Interrupt } rescue p :int
e = StandardError.new("base")
p e.message, e.full_message.class, e.inspect
e2 = e.exception("new msg")
p e2.message, e2.class, e.equal?(e2)
p ArgumentError.new.message, RuntimeError.new(nil).message rescue p $!
p StandardError.ancestors.take(3), ZeroDivisionError.superclass, KeyError.superclass, StopIteration.superclass
