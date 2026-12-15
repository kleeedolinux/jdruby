# Kernel#dup must call initialize_dup (which calls initialize_copy); a user-defined
# initialize_dup is skipped by jdruby (std7). activemodel: Errors#dup, AttributeSet#dup,
# Attribute#dup - 7 of activemodel's 9 remaining failures. Expected (CRuby 4.0.9):
# false / false false / 1 / 1
class A; attr_reader :x; def initialize = @x = [1]; def initialize_dup(o) = (@x = @x.dup; super); end
a = A.new
p a.dup.x.equal?(a.x)
class B; attr_reader :x; def initialize = @x = [1]; def initialize_copy(o) = (@x = @x.dup; super); end
b = B.new
p b.dup.x.equal?(b.x), b.clone.x.equal?(b.x)
class C < Hash; def initialize_dup(o) = (@d = 1; super); end
p C.new.dup.instance_variable_get(:@d)
class D < Array; def initialize_clone(o, freeze: nil) = (@d = 1; super); end
p D.new.clone.instance_variable_get(:@d)
