# In-process call-cost probe (cg9): warms up, then times each kernel with
# Process.clock_gettime; prints the best of 5 in ms. Usage: jdruby inproc.rb
def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)

class Node
  def initialize(l, r) = (@l = l; @r = r)
  attr_reader :l, :r
end
def tree(d) = d == 0 ? Node.new(nil, nil) : Node.new(tree(d - 1), tree(d - 1))
def check(t) = t.l ? 1 + check(t.l) + check(t.r) : 1

class Acc
  def initialize = @n = 0
  def add(x) = @n += x
  attr_reader :n
end
def calls(k)
  a = Acc.new
  i = 0
  while i < k
    a.add(i)
    i += 1
  end
  a.n
end

# bench/kernels/binary_trees.rb's kernel (Array pairs)
def item_check(tree)
  return 1 if tree[0].nil?
  1 + item_check(tree[0]) + item_check(tree[1])
end
def bottom_up_tree(depth)
  return [nil, nil] if depth == 0
  depth -= 1
  [bottom_up_tree(depth), bottom_up_tree(depth)]
end

# INPROC_CPU=1: thread CPU time instead of wall time (less noise on a loaded box)
CLK = ENV["INPROC_CPU"] ? Process::CLOCK_THREAD_CPUTIME_ID : Process::CLOCK_MONOTONIC
def best(name)
  t = []
  r = nil
  (ENV["INPROC_N"] || 5).to_i.times do
    t0 = Process.clock_gettime(CLK)
    r = yield
    t << (Process.clock_gettime(CLK) - t0) * 1000
  end
  puts format("%-8s %8.1f ms  (%s)", name, t.min, r)
end

10.times { fib(20); check(tree(8)); calls(10_000); item_check(bottom_up_tree(8)) }
best("fib32") { fib(32) }
best("trees") { check(tree(18)) }
best("calls") { calls(5_000_000) }
best("btrees") { item_check(bottom_up_tree(18)) }
