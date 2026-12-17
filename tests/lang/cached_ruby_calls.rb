# Runtime dispatch into Ruby must follow changes of visibility and code,
# including through aliases, splats, keyword calls and escaping blocks.
class DynamicCalls
  def add(x, step: 1)
    block_given? ? yield(x + step) : x + step
  end
  alias saved_add add

  def remember(&block)
    @block = block
  end

  def run(x) = @block.call(x)
end

def mixed_calls(obj, args, step)
  obj.send(:add, *args) + obj.public_send(:add, *args) + obj.add(*args, step: step)
end

obj = DynamicCalls.new
args = [10]
sum = 0
12_000.times { sum += mixed_calls(obj, args, 2) }
p sum
3.times do |i|
  obj.send(:remember) { |x| x + i }
  p obj.run(10), obj.send(:add, 10) { |n| break n * 2 }
end

class DynamicCalls
  private :add
end
2.times do
  p obj.send(:add, 10)
  begin
    obj.public_send(:add, 10)
  rescue NoMethodError => e
    p e.name
  end
end
class DynamicCalls
  def add(x, step: 1) = x - step
end
p mixed_calls(obj, args, 2), obj.send(:saved_add, 10), obj.public_send(:add, 10)

# Absent keywords must still run their defaults in declaration order.
def optional(x, y = x + 1, first: y + 2, last: first + 3, &block)
  block ? block.call(first, last) : first + last
end

sum = 0
15_000.times { |i| sum += optional(i) }
p sum, optional(1, 5) { |a, b| [a, b] }
p optional(1, first: 9), optional(1, last: 12) { |a, b| [a, b] }
