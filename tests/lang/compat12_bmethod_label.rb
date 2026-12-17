class C12A
  define_method(:foo) { [1].each { raise "x" } }
  define_method(:bar) { caller_locations(0, 1)[0].label }
  define_method(:baz) { __method__ }
  def plain = [1].map { caller_locations(0, 1)[0].label }.first
end
begin
  C12A.new.foo
rescue => e
  puts e.backtrace.map { |l| l.sub(/^.*?:\d+:/, "") }
end
p C12A.new.bar, C12A.new.baz, C12A.new.plain
m = Module.new { define_method(:q) { caller(0, 1)[0].sub(/^.*?:\d+:/, "") } }
o = Object.new.extend(m)
p o.q
define_method(:top_m) { caller_locations(0, 1)[0].label } rescue nil
p((top_m rescue :none))
