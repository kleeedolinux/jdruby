# cg18: multi-file app for `jdruby build` (tests/aot): require_relative,
# __dir__, File.read of an embedded file, DATA, eval, stdlib requires.
require_relative "lib/greeter"
require_relative "lib/shapes/circle"
require "json"
require "set"

g = Greeter.new("aot")
puts g.hello
puts Shapes::Circle.new(2).area.round(3)
puts File.basename(__FILE__)
puts File.read(File.join(__dir__, "lib", "data.txt")).strip
puts File.exist?(File.join(__dir__, "lib", "greeter.rb"))
puts JSON.generate({ "a" => [1, 2, Set[3, 4].size] })
puts JSON.parse('{"x": [true, null, 1.5]}').inspect
puts eval("[1, 2, 3].map { |x| x * #{g.factor} }.sum")
code = "def dyn(n) = n < 2 ? n : dyn(n - 1) + dyn(n - 2)"
eval(code)
puts dyn(20)
puts $LOADED_FEATURES.any? { |f| f.end_with?("lib/greeter.rb") }
puts DATA.read
__END__
data after end
