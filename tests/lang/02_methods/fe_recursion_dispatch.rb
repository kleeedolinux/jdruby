def fact(n) = n <= 1 ? 1 : n * fact(n - 1)
p fact(20), fact(30)
def ack(m, n)
  if m == 0 then n + 1
  elsif n == 0 then ack(m - 1, 1)
  else ack(m - 1, ack(m, n - 1))
  end
end
p ack(2, 3)
def even?(n) = n == 0 ? true : odd?(n - 1)
def odd?(n) = n == 0 ? false : even?(n - 1)
p even?(10), odd?(7)
class Shape
  def area = raise(NotImplementedError)
  def describe = "#{self.class.name.downcase} #{area}"
end
class Sq < Shape
  def initialize(s) = @s = s
  def area = @s * @s
end
class Circ < Shape
  def initialize(r) = @r = r
  def area = (3.14 * @r * @r).round(1)
end
p [Sq.new(2), Circ.new(1)].map(&:describe)
begin
  Shape.new.describe
rescue NotImplementedError => e
  p e.class
end
module Walk; def move = "walk"; end
module Swim; def move = "swim+#{super rescue 'none'}"; end
class Duck
  include Walk
  include Swim
end
p Duck.new.move, Duck.ancestors.take(3)
class Integer
  def double = self * 2
end
p 4.double, 4.respond_to?(:double)
class Memo
  def initialize = @c = {}
  def fib(n) = @c[n] ||= n < 2 ? n : fib(n - 1) + fib(n - 2)
end
p Memo.new.fib(80)
def deep(n) = n.zero? ? :bottom : deep(n - 1)
p deep(5000)
begin
  def inf(n) = inf(n + 1)
  inf(0)
rescue SystemStackError => e
  p e.class
end
p 5.send(:double), 5.public_send(:double)
o = Object.new
def o.method_missing(n, *) = n.to_s.end_with?("?") ? true : super
p o.anything?
