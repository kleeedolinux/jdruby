def foo; raise "boom"; end
class Foo; def bar; [1].each { yield }; end; def self.k; end; end
begin; foo; rescue => e; puts e.backtrace; end
begin; Foo.new.bar { raise ArgumentError }; rescue => e; puts e.backtrace; end
begin; 1.zork; rescue => e; puts e.message; end
begin; nil.zork; rescue => e; puts e.message; end
begin; Foo.zork; rescue => e; puts e.message; end
begin; zork; rescue NameError => e; puts e.message; end
begin; Foo.new.zork; rescue => e; puts e.message; end
begin; Integer("x"); rescue => e; puts e.message; puts e.backtrace; end
def kw(a, b: 1); end
begin; kw(1, c: 2); rescue => e; puts e.message; end
begin; kw(); rescue => e; puts e.message; end
def rk(a:); end
begin; rk(1); rescue => e; puts e.message; end
p Object.new.inspect.sub(/0x\h+/, "X")
p 1e20, 1e16, 1e15, 1.0e-4, 0.0001, 0.00001, 1.0/3, 100.0, -0.0, 2.5e-10
p({a: 1, "b" => 2, 3 => [nil, true]})
p :"foo bar", :foo?, :+, "a\tbé\x00"
p 1..2, (1...), Struct.new(:a).new(1)
begin; "a".frozen_thing; rescue => e; puts e.message; end
begin; "a".freeze << "b"; rescue => e; puts e.message; puts e.class; end
begin; [].fetch(3); rescue => e; puts e.message; end
begin; {}.fetch(:x); rescue => e; puts e.message; end
begin; 1 + "a"; rescue => e; puts e.message; end
begin; 1 / 0; rescue => e; puts e.message; end
p RUBY_VERSION
def m2; raise TypeError, "tt"; end
m2
