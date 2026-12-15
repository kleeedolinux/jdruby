# Self-recursive methods are unrolled once by the code generator (an
# always-inline copy). Redefinition, subclass overrides, singleton methods,
# exceptions and backtraces through the copy must behave like plain calls.

def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)
p fib(20)

# redefinition in the middle of the recursion
$depth = 0
def walk(n)
  return 0 if n == 0
  if n == 5
    Object.class_eval { def walk(n) = 1000 + n }
  end
  1 + walk(n - 1)
end
p walk(8)
p walk(8)

# subclass override seen through the copy
class A
  def f(n) = n == 0 ? [:a] : f(n - 1) + [:a]
end
class B < A
  def f(n) = n == 0 ? [:b] : super(n) + [:b]
end
p A.new.f(3)
p B.new.f(2)

# singleton method on the receiver
o = A.new
def o.f(n) = n == 0 ? [:s] : super(n)
p o.f(2)

# exceptions raised deep inside: every frame is still in the backtrace
def boom(n)
  raise ArgumentError, "deep" if n == 0
  boom(n - 1)
end
begin
  boom(5)
rescue ArgumentError => e
  p e.message
  p e.backtrace.count { |l| l.include?("'boom'") || l.include?("`boom'") || l.include?("boom") }
end

# caller depth through the copy
def depth(n) = n == 0 ? caller.size : depth(n - 1)
p depth(6) - depth(0)

# non-fixnum arguments fall back to the generic operators
p fib(10.0)
def fact(n) = n <= 1 ? 1 : n * fact(n - 1)
p fact(25)
