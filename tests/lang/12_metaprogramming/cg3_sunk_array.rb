# Array literals read only by .size/.length/.empty? are not allocated
# (jdruby-opt escape.rs); every other use and every redefinition must still
# see a real Array.

n = 0
10.times { |k| n += [k, k + 1, k + 2].size }
p n
p [].empty?, [1].empty?, [1, 2].length

# escapes: stored, passed, returned, captured, used twice
a = [1, 2, 3]
p a.size, a
def ret = [4, 5]
p ret.size
keep = []
3.times { |i| x = [i, i]; keep << x; p x.size }
p keep
b = [7, 8]
f = -> { b.size }
p f.call
class Holder
  def initialize = @v = [1, 2, 3]
  def size = @v.size
  def v = @v
end
h = Holder.new
p h.size, h.v

# redefinition in the middle of a loop
s = 0
6.times do |i|
  if i == 3
    class Array
      alias_method :orig_size, :size
      def size = orig_size * 100
    end
  end
  s += [i, i].size
end
p s
class Array
  def size = orig_size
end
p [1, 2, 3].size

# a subclass-free but extended singleton cannot be reached (fresh literal),
# but a refinement-like global prepend must be honoured
module Big
  def length = 42
end
Array.prepend(Big)
p [1].length
p [1, 2].size

# exception inside an element expression: nothing allocated half-way
begin
  [1, (raise "boom"), 3].size
rescue => e
  p e.message
end
