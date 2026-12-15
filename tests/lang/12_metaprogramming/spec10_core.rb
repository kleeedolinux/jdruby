# spec10: core-class fixes (ruby/spec main set)
# String#split: captures and limit
p "hi!".split(/()/, -1), "aBaBa".split(/(B)()()/, 2), (("1.2".split(".", nil)) rescue $!.class)
# Enumerable#compact / #zip conversions
class E10; include Enumerable; def each; yield 1; yield nil; yield 2; end; end
p E10.new.compact, E10.new.zip(4..6), (E10.new.zip(Object.new) rescue $!.class)
# Array#hash of recursive arrays; repeated_combination size
rec = []; rec << rec
p rec.hash == [rec].hash, [1, 2, 3].repeated_combination(2).size, [].inspect.encoding
# Struct.new with a String name, invalid names
p [(Struct.new("lower") rescue $!.class), Struct.new("Spec10S").name]
# Module#deprecate_constant
m = Module.new; m.const_set(:OLD, 1); m.deprecate_constant(:OLD)
p [(m.deprecate_constant(:NOPE) rescue $!.class), m::OLD, (Object.const_get("") rescue $!.class)]
# String#to_sym keeps the encoding; Symbol aliases
s = "caf\xE9".b.to_sym
p s.encoding, s.inspect, Symbol.instance_method(:===) == Symbol.instance_method(:==)
# String#initialize returns self; Complex(nil, exception: false)
p String.new.send(:initialize, "x"), Complex(nil, exception: false), (Complex(:a, 1, exception: false) rescue $!.class)
# Lazy#take size, lazy methods need a block, Chain#rewind
p loop.lazy.take(5).size, ((1..2).lazy.map rescue $!.class), (1..3).each_slice(2).size
