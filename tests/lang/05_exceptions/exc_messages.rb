def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { 1 + nil }
t { 1 + "a" }
t { "a" + 1 }
t { nil + 1 }
t { [1].first("x") }
t { Integer([]) }
t { :sym.unknown_meth }
t { Object.new.foo(1) }
t { BasicObject.new.inspect }
t { raise "custom" }
t { raise ArgumentError }
t { raise TypeError.new("typed") }
t { def m(a) = a }
t { m }
t { m(1, 2) }
t { def k(a:) = a }
t { k(b: 1) }
t { 1.upto }
t { Comparable.new }
t { Class.new.new(1) }
t { [].fetch(5) }
t { {}.fetch(:z) }
t { "abc".to_sym.call }
t { nil.upcase }
t { 5.times.next.foo }
t { Hash.new(1) { 2 } }
t { Struct.new(:a).new(1, 2) }
t { "x" * -1 }
t { [1, 2].first(1, 2) }
