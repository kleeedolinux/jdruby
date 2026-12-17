# cpx2: one Ruby-to-Ruby call in a loop (for --dump-llvm / llc inspection of the call sequence).
class K
  def m1(x); x; end
end
def run(k, n)
  i = 0
  while i < n
    k.m1(i)
    i += 1
  end
end
run(K.new, (ARGV[0] || 3_000_000).to_i)
