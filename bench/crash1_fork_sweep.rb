# crash1 regression: fork while the background sweeper holds the heap lock.
# Before the fix (no fork handlers in jdruby-gc) a child could deadlock in
# heap::lock_heap (inherited locked by the parent's jdgc-sweep thread).
# Deterministic with the debug knob (helper holds the lock 3 ms per batch):
#   JDRUBY_GC_SWEEP_HOLD_US=3000 timeout 120 jdruby bench/crash1_fork_sweep.rb 300 -> "ok 300"
#   same + JDRUBY_GC_FORK_SAFE=0 (fork handlers off = the old behaviour) -> hangs
n = (ARGV[0] || 1000).to_i
keep = []
n.times do |r|
  # short-lived garbage: young collections hand blocks to the sweeper
  3_000.times { |i| keep << "g#{i}" if i % 4999 == 0; [i, i.to_s, "x" * 40] }
  keep.clear if keep.size > 1000
  pid = Process.fork do
    x = (1..3_000).map { |i| "c#{i}" * 3 }
    exit!(x.size == 3_000 ? 0 : 1)
  end
  Process.wait(pid)
  raise "child #{r} failed #{$?.inspect}" unless $?.success?
end
puts "ok #{n}"
