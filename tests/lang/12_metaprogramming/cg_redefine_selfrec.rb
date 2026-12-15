# Self-recursive methods (one level inlined into themselves with
# JDRUBY_SELFINL=1, promoted from the interpreter in tiered mode): the
# method redefined mid-recursion, an operator redefined while hot, and a
# singleton override on the receiver must all be seen at once.
def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)
p fib(20)

$hit = 0
def rec(n)
  return 0 if n == 0
  if n == 5 && $hit == 0
    $hit = 1
    Object.class_eval { def rec(n) = 100 + n }
  end
  1 + rec(n - 1)
end
2000.times { |i| $hit = 1; rec(3) }
$hit = 0
p rec(8)
p rec(8)

def sum(n) = n == 0 ? 0 : n + sum(n - 1)
3000.times { sum(10) }
class Integer
  alias_method :old_plus, :+
  def +(o) = old_plus(o).old_plus(1000)
end
p sum(3)
class Integer
  alias_method :+, :old_plus
end
p sum(3)

def depth(n) = n == 0 ? [] : [n] + depth(n - 1)
3000.times { depth(4) }
o = self
def o.depth(n) = n == 0 ? [:single] : [n] + depth(n - 1)
p depth(3)

def boom(n)
  raise "deep #{n}" if n == 0
  boom(n - 1)
end
2000.times { begin; boom(3); rescue; end }
begin
  boom(4)
rescue => e
  p e.message
  p e.backtrace.size >= 5
end
