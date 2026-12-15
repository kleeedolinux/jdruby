# GC latency benchmark: a large live heap plus steady allocation.
#
#   LIVE_MB=500 ITERS=4000 ruby bench/gc/latency.rb
#
# Builds about LIVE_MB of long-lived data (linked nodes, arrays of arrays,
# hashes, strings), then runs ITERS iterations that each allocate short-lived
# garbage, replace medium-lived objects in a ring, and mutate random old
# objects (stores of young objects into old ones exercise the write barrier).
# Every iteration is timed; a GC pause shows up as a long iteration. Prints
# the iteration-time distribution (p50/p99/max, ms), the largest gap, and a
# checksum that must match across implementations.

LIVE_MB = (ENV["LIVE_MB"] || "500").to_i
ITERS = (ENV["ITERS"] || "4000").to_i
# One "unit" (string, 3 arrays, hash, node) is ~640 bytes live in JDRuby
# (JDGC live_mb), ~1 KiB in CRuby 4.0.
UNITS = LIVE_MB * 1640

def now
  Process.clock_gettime(Process::CLOCK_MONOTONIC)
end
T_START = now
# GC_PROFILE=1 (CRuby): per-GC times from GC::Profiler and total GC time
# from GC.stat(:time), printed at the end for a like-for-like comparison
# with JDGC_STATS (pause p50/p99/max, mutator utilisation).
GC::Profiler.enable if ENV["GC_PROFILE"] == "1"

class Node
  attr_accessor :next_node, :payload, :id
  def initialize(id, nxt, payload)
    @id = id
    @next_node = nxt
    @payload = payload
  end
end

seed = 12345
rnd = lambda { seed = (seed * 1103515245 + 12345) & 0x7fffffff }

t_build = now
# Units grouped into chunks so the old heap is a wide graph, not one list.
chunks = []
head = nil
i = 0
build_gap = 0.0
tc = now
while i < UNITS
  t = now
  build_gap = t - tc if t - tc > build_gap
  tc = t
  chunk = []
  j = 0
  while j < 64 && i < UNITS
    s = "str#{i}-" * 6                       # ~60-byte string
    a = [i, i + 1, [i, s], [i * 2]]          # array of arrays
    h = { id: i, name: s, list: a }          # small hash
    head = Node.new(i, head, h)              # linked node
    chunk << head
    j += 1
    i += 1
  end
  chunks << chunk
end
build_s = now - t_build

ring = Array.new(4096)
times = []
checksum = 0
t0 = now
k = 0
while k < ITERS
  t = now
  # short-lived garbage
  m = 0
  while m < 200
    tmp = [m, m + 1, "t#{m}"]
    checksum = (checksum + tmp[0] + tmp[2].size) & 0xffffff
    m += 1
  end
  # medium-lived: ring of recent objects
  r = 0
  while r < 20
    ring[rnd.call % ring.size] = { k: k, v: [k, r].join(",") }
    r += 1
  end
  # mutate old objects: store young objects into old arrays/hashes/nodes
  r = 0
  while r < 10
    c = chunks[rnd.call % chunks.size]
    n = c[rnd.call % c.size]
    n.payload[:list][3] = [k, r]
    n.payload[:extra] = "m#{k}"
    checksum = (checksum + n.id) & 0xffffff
    r += 1
  end
  times << (now - t)
  k += 1
end
total = now - t0

# checksum over the live heap (verifies nothing was lost)
walk = 0
n = head
while n
  walk = (walk + n.payload[:list][0] + n.payload[:name].size) & 0xffffff
  n = n.next_node
end

sorted = times.sort
pct = lambda { |p| sorted[[(sorted.size * p).to_i, sorted.size - 1].min] * 1000.0 }
printf("live_mb=%d units=%d build_s=%.2f build_max_chunk_ms=%.3f iters=%d loop_s=%.3f\n", LIVE_MB, UNITS, build_s, build_gap * 1000.0, ITERS, total)
printf("iter_ms p50=%.3f p99=%.3f p999=%.3f max=%.3f\n", pct.call(0.5), pct.call(0.99), pct.call(0.999), sorted[-1] * 1000.0)
printf("checksum=%d walk=%d\n", checksum, walk)
if ENV["GC_PROFILE"] == "1"
  wall = now - T_START
  gcs = GC::Profiler.raw_data.map { |d| d[:GC_TIME] * 1000.0 }.sort
  gpct = lambda { |p| gcs.empty? ? 0.0 : gcs[[(gcs.size * p).to_i, gcs.size - 1].min] }
  gc_ms = GC.stat(:time)
  printf("ruby_gc count=%d minor=%d major=%d gc_time_ms=%d wall_s=%.3f mutator_util=%.1f%% profiler_n=%d p50=%.3f p99=%.3f max=%.3f ms\n",
         GC.count, GC.stat(:minor_gc_count), GC.stat(:major_gc_count), gc_ms, wall,
         100.0 * (1 - gc_ms / 1000.0 / wall), gcs.size, gpct.call(0.5), gpct.call(0.99), gcs.empty? ? 0.0 : gcs[-1])
end
