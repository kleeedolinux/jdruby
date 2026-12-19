class C13Elements
  include Enumerable
  def each(&block)
    yield
    yield 1
    yield 2, 3
    yield 4, 5, 6
  end
end
data = C13Elements.new
p data.count { |*parts| parts.size == 2 }
p data.take_while { |*parts| parts.size < 3 }
class C13Arity
  include Enumerable
  def each(&block) = yield block.arity
end
p C13Arity.new.map { |a, b| a }
p ({}.any?(1, 2) rescue $!.class)

numbers = [3, 1, 2]
numbers.sort_by! do |n|
  numbers << 0 if n == 1
  n
end
p numbers

offset = Object.new
def offset.to_int
  puts 'converted'
  4
end
p [1, 2].each.with_index(offset).to_a
p (0..).lazy.to_enum(:with_index, 10).first(3)
p [1, 2, 4, 5].chunk.with_index { |x, i| x - i }.to_a
p [1, 2, 3].lazy.chunk.each { |x| x.odd? }.force
arr = [1, 2]
product = Enumerator::Product.new(arr)
arr << product
p product.inspect
