require "ostruct"
o = OpenStruct.new(a: 1, "b" => 2)
o.c = 3
p o.a, o.b, o.c, o[:a], o.to_h, o.respond_to?(:c), o.d
o[:e] = 5
p o.e, o == OpenStruct.new(a: 1, b: 2, c: 3, e: 5)
o.delete_field(:a)
p o.to_h, o.inspect
p o.each_pair.to_a, o.dig(:b)
