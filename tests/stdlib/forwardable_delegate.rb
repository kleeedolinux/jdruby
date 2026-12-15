require "forwardable"
require "delegate"
class Queue2
  extend Forwardable
  def_delegators :@a, :size, :<<, :first
  def_delegator :@a, :last, :peek_last
  def initialize = @a = []
end
q = Queue2.new
q << 1 << 2
p q.size, q.first, q.peek_last
class Wrap < SimpleDelegator
  def extra = __getobj__.size * 10
end
w = Wrap.new([1, 2, 3])
p w.size, w.extra, w.map { |x| x + 1 }, w == [1, 2, 3], w.is_a?(Wrap)
w.__setobj__([9])
p w.first
class Arr < DelegateClass(Array)
  def initialize(a) = super(a)
  def sum2 = sum * 2
end
a = Arr.new([1, 2])
p a.sum2, a.length, a.respond_to?(:each)
begin
  w.nope
rescue NoMethodError => e
  p e.name
end
module Single
  extend SingleForwardable
  def_delegator :"[1,2,3]", :max
end
p Single.max
