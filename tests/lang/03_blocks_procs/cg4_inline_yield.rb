# cg4: a yielding method called with a literal block is inlined together
# with the block body (jdruby-opt inline.rs). next/break/exceptions,
# backtraces and redefinition must behave as with real calls.
def each_n(n)
  i = 0
  while i < n
    yield i
    i += 1
  end
  :done
end

s = 0
r = each_n(100) { |x| s += x & 15 }
p [s, r]

# next with a value, break with a value
acc = []
r = each_n(10) do |x|
  next if x.odd?
  acc << x
end
p acc, r
r = each_n(10) { |x| break x * 100 if x == 4 }
p r

# exception inside the block: backtrace shows block / method / main
def twice
  yield 1
  yield 2
end
begin
  twice { |v| raise ArgumentError, "v=#{v}" if v == 2 }
rescue ArgumentError => e
  p e.message
  puts e.backtrace.first(3).map { |l| l.sub(/^.*?:/, "") }
end
twice { |v| puts caller(0, 3).map { |l| l.sub(/^.*?:/, "") } if v == 1 }

# block arity differs from the yield: not inlined, same semantics
def pair = yield(1, 2)
p pair { |a| a }
p pair { |a, b, c| [a, b, c] }

# redefinition of the yielding method in the middle of a loop
out = []
k = 0
while k < 4
  out << twice { |v| v * 10 }
  if k == 1
    def twice = yield(7)
  end
  k += 1
end
p out

# the block's variables stay local to each call
def thrice
  yield
  yield
  yield
end
n = 0
thrice { m = (defined?(m) ? 1 : 0); n += 1 + m }
p n
