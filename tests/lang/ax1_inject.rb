# ax1: Array#inject / reduce walk the Array directly unless #each is overridden.
a = [1, 2, 3, 4]
p a.inject { |m, x| m + x }, a.inject(10) { |m, x| m * x }, a.reduce(:+), a.reduce(1, :*)
p [].inject { |m, x| m + x }, [].inject(5) { |m, x| m + x }, [7].inject { |m, x| raise "no" }
p a.inject { |m, x| break :stop if x == 3; m + x }
p [[1, 2], [3, 4]].inject(0) { |m, (x, y)| m + x * y }
p [1.5, 2.5].inject(:+), %w[a b c].inject { |m, x| m + x }, [2**70, 1].inject(:+)
begin
  a.inject
rescue ArgumentError, LocalJumpError => e
  puts e.class
end
b = [1, 2, 3]
p b.inject(0) { |m, x| b << 9 if b.size < 6; m + x }
p b
class Evens < Array
  def each
    super { |x| yield x if x.even? }
  end
end
e = Evens.new([1, 2, 3, 4, 5, 6])
p e.inject(:+), e.inject(0) { |m, x| m + x }, e.reduce { |m, x| m * x }
class Plain < Array; end
p Plain.new([1, 2, 3]).inject(:+), Plain.new([1, 2, 3]).inject { |m, x| m - x }
s = [1, 2, 3]
def s.each
  yield 100
  yield 200
end
p s.inject(:+), s.inject { |m, x| m + x }
h = Array.new(70_000)
h[69_999] = 2
p h.inject(0) { |m, x| m + (x || 1) }
class Array
  alias old_each each
  def each(&b)
    old_each { |x| b.call(x * 2) }
  end
end
p [1, 2, 3].inject(:+), [1, 2, 3].inject(0) { |m, x| m + x }
class Array
  alias each old_each
end
p [1, 2, 3].inject(:+), [1, 2, 3].inject(0) { |m, x| m + x }
