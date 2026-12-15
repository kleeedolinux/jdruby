# Class#dup must copy the singleton class (activesupport deep_mergeable_test, 2 E:
# `OtherWrapper = Wrapper.dup` where Wrapper is a Struct with a redefined self.[]).
S = Struct.new(:u) do
  class << self
    remove_method :[]
    def [](v) = new(v * 2)
  end
end
p S[1].u
D = S.dup
p D[1].u
p D.new(3).u
C = Class.new { def self.hi = :hi }
p C.dup.hi
