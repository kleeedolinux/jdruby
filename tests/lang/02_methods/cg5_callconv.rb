# Register entry points, lazily linked frames, hoisted class checks
# (jdruby-codegen emit.rs reg_entry / lazy_fr / jd_class_of_inv).

def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)
p fib(20)

# arity errors through the public entry (send, direct call, method object)
def two(a, b) = a + b
p two(1, 2)
[[1], [1, 2, 3]].each do |args|
  begin
    two(*args)
  rescue ArgumentError => e
    p e.message
    p e.backtrace.first[/'.*'/]
  end
end
begin
  method(:two).call(1)
rescue ArgumentError => e
  p e.message
end

# a leaf method that raises from an operator fallback: its frame is in the
# backtrace even though the fast path never links it
def leaf(x) = x + 1
begin
  leaf(nil)
rescue NoMethodError => e
  p e.backtrace.first(2).map { |l| l[/'.*'/] }
end
def leaf_cmp(x) = x < 2 ? :lt : :ge
p leaf_cmp(1), leaf_cmp(5)
begin
  leaf_cmp("a")
rescue ArgumentError, NoMethodError => e
  p e.class
  p e.backtrace.first(2).map { |l| l[/'.*'/] }
end

# caller / __method__ from a method entered through the register entry
def who(n) = n == 0 ? [__method__, caller(0, 2).map { |l| l[/'.*'/] }] : who(n - 1)
p who(3)

# recursion depth: SystemStackError, then still usable
def deep(n) = deep(n + 1) + 1
begin
  deep(0)
rescue SystemStackError => e
  p e.class
end
p fib(10)

# self gets a singleton class in the middle of a recursion: the cached class
# check must miss and the new method must be seen
class Walker
  def walk(n)
    if n == 3
      def self.step(n) = :singleton
    end
    return [] if n == 0
    [step(n)] + walk(n - 1)
  end
  def step(n) = n
end
p Walker.new.walk(5)

# method redefined during recursion
class Rec
  def r(n)
    if n == 2
      Rec.class_eval { def r(n) = :redefined }
    end
    n == 0 ? [] : [n, r(n - 1)]
  end
end
p Rec.new.r(4)

# keyword-taking method called after a kwargs call left the flag
def kw(a, k: 1) = [a, k]
def plain(a) = a
p kw(1, k: 2), plain(3), kw(4)
p plain({ k: 5 })

# ensure/rescue in a leaf with lazily linked frame
def ens(x)
  x + 1
rescue TypeError, NoMethodError
  :rescued
ensure
  $ens = :ran
end
p ens(1), ens(nil), $ens
