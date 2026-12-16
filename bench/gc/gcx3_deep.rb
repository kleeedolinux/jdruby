# gcx3: young collections under a deep native stack (stack-scan cost).
#   DEPTH=400 jdruby bench/gc/gcx3_deep.rb   (JDRUBY_GC_STATS=1 for phases)
DEPTH = (ENV["DEPTH"] || "400").to_i
ROUNDS = (ENV["ROUNDS"] || "3000000").to_i
def work
  keep = []
  i = 0
  while i < ROUNDS
    s = "x" * 24
    keep << s if i % 1000 == 0
    keep.shift if keep.size > 2000
    i += 1
  end
  keep.size
end
def down(n, a, b)
  return work if n == 0
  [1].each { |x| return down(n - 1, b, a + x) }
end
t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
r = down(DEPTH, 1, 2)
puts "kept #{r} gcs #{GC.count} #{((Process.clock_gettime(Process::CLOCK_MONOTONIC) - t) * 1000).round} ms"
