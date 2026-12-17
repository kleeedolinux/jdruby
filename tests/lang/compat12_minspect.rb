o = Object.new
def o.foo; end
puts o.method(:foo).unbind.inspect.sub(/0x\h+/, "X")
puts o.method(:foo).inspect.sub(/0x\h+/, "X")
class C12K; def self.z(a); end; def i; end; end
puts C12K.method(:z).unbind.inspect, C12K.method(:z).inspect
puts String.instance_method(:size).inspect, 1.method(:+).unbind.inspect
puts C12K.new.method(:i).inspect.sub(/0x\h+/, "X"), C12K.instance_method(:i).inspect
