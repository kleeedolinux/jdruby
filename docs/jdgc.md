# JDGC timing, memory and safety

JDGC divides a 32 KiB block into 128-byte lines. Threads allocate into
contiguous runs of free lines. Young collections trace roots and references
from older objects. Full cycles spread the marking work over many pauses.
Sweeping can run on a background thread or during an allocation.

Three measurements answer different questions.

* **Pause time** includes the wait for other threads to stop, the collector's
  work and resuming execution. The `all` histogram also includes explicit
  heap walks such as `ObjectSpace.count_objects`. JDGC reports these as
  `walk` and excludes them from its pacing decisions.
* **Iteration or request time** includes work outside pauses, including
  allocation, waiting for the heap lock, lazy sweeping and application code.
* **Peak RSS** includes the VM, native libraries, JIT code and committed
  heap pages. The logical input size of a benchmark can differ substantially
  from its RSS.

## Controls

The values below describe the default runtime on Linux. Set experimental
options only when testing their particular behavior.

| Option | Behavior |
|---|---|
| `JDRUBY_GC_SLICE_US=40` | Target work duration of a full-cycle slice. Work units, synchronization and extra work to finish a cycle can exceed it. |
| `JDRUBY_GC_SLICE_KB=0` | Resume incremental work on an allocation slow path. A positive value spaces out slices by allocated KiB. |
| `JDRUBY_GC_YOUNG_US` | A positive value requests pause-based nursery sizing. By default the controller uses time spent on young collections. |
| `JDRUBY_GC_MEMLIMIT=256m` | Example soft RSS target. Unset or zero disables it. Accepts KiB, MiB or GiB with suffixes `k`, `m`, `g`. Plain numbers mean MiB. |
| `JDRUBY_GC_THREADS` | Background sweepers. Defaults to one on systems with at least two available CPUs and zero otherwise. |
| `JDRUBY_GC_STATS=1` | Print pause percentiles and phase totals on exit. The histogram retains the most recent 131,072 pauses. Ordinary runs retain 4,096. Lifetime counters continue after wraparound. |
| `JDRUBY_GC_PAUSE_LIMIT_US=500` | Example threshold for logging the phases of individual slow pauses. |

During rapid growth the collector checks how much garbage the last full
cycle recovered. When nearly the whole graph survives, JDGC can delay
another full scan. It reevaluates the decision after each cycle and disables
that relaxation under a configured memory limit. Near the soft target it
limits nursery growth and keeps fewer free blocks. An application can exceed
the target through its live data or memory outside the collector.

### When a program allocates faster than marking can finish

An ordinary thread-local refill can supply almost 30 KiB of small objects.
A program that continually links new objects into the old graph can create
more references in that space than one short marking slice can trace.
Before the refill change, one Windows debug run of
`concurrent_barrier_failure_finishes_in_pauses` still had 33,891 entries
on the mark stack after 200,000 iterations. That test forces a barrier
failure with two markers and gives each marking slice a one-nanosecond
budget to stress the fallback.

During full marking JDGC counts the bytes allocated since the cycle began,
charging large buffers at one eighth of their size. Once this reaches the
larger of the heap goal and four nursery budgets, the allocator supplies
small objects in runs of up to 4 KiB. Each refill gives marking another
chance to run, even within a block whose free bytes were already counted.
The allocator resumes with the next unused line in the same block and
returns to normal refill sizes after marking. Inline bump allocation stays
unchanged. Existing limits on the work of each slice still apply.

### Sweeping during allocation

An allocating thread can also stall outside a recorded pause. If a sweep
is still pending after four nursery budgets of allocation, the thread
must drain the queue before starting another collection. To spread that
cost over a full sweep, JDGC sizes each refill from the remaining space
and the number of blocks left to sweep. It plans for eight blocks per
refill, with a minimum refill target of 1 KiB.

The first sweep batch on the slow path normally covers up to four blocks.
With at least 4,096 blocks left in a full sweep, it can handle up to 16.
The collector checks a 50 µs target every four ordinary blocks. Larger
objects, later batches and forced completion can take longer.
`JDRUBY_GC_STATS=1` reports the longest individual sweep or trimming
batch outside pauses as `JDGC lazy_sweep max`. The `forced` count tracks
how often an allocation had to drain the queue at four nursery budgets.

### Testing the collector

The regression tests cover line boundaries, large buffers, four concurrent
mutators, writes to old objects and fallback after a failed process-wide
barrier. Run the collector suite in both debug and optimized builds.

```sh
cargo test -p jdruby-gc -- --test-threads=1
cargo test --release -p jdruby-gc -- --test-threads=1
```

## Safety and Ruby behavior

* Compile-time assertions check the offsets, alignment and capacity of block
  metadata and the constants shared with inline allocation in compiled code.
  The heap verifier checks object boundaries, mark bits and counts by size.
* At the hard heap limit a medium allocation can use part of a previously
  occupied block. The allocator verifies that a single run of unmarked lines
  fits before it clears any bytes. The regression test fills lines on either
  side and checks their contents and allocation bits after the refill.
* The index of large mappings removes pages as objects die. Extending a
  mapping adds only the new pages. This bounds metadata growth under churn.
* A parked native stack is reread on each scan. JDGC batches comparisons
  in groups of 32 words and rechecks candidates whose heap membership can
  change. Verification bypasses the cache. Thread allocation totals include
  local counts and transfer them when a thread exits.
* `GC.stat_heap` groups objects by size using Ruby's five slot labels.
  Objects larger than 320 bytes, including separate mappings, use the last
  group. Blocks can host several sizes, so page counts overlap and free space
  has no per-size reservation. In-place growth can move an object to another
  group. `GC::Profiler` keeps up to 4,096 collection records.
* The default collector leaves objects in place. `GC.auto_compact=` stores a
  preference. `GC.compact` runs a full collection. The per-type movement maps
  are empty. `GC.verify_compaction_references` runs two full collections with
  pending finalizers and a consistency check. Object evacuation and concurrent
  marking remain experimental.

For a diagnostic run, combine `JDRUBY_GC_STRESS=1`, `JDRUBY_GC_VERIFY=1`
and `JDRUBY_GC_CHECK=1`. This increases collection frequency, independently
checks reachability and validates precise pointers. These checks can abort
on a violated invariant. Benchmark with those switches unset.

## What other collectors teach us

Go uses a [concurrent, non-moving mark-and-sweep collector](https://github.com/golang/go/blob/go1.27.5/src/runtime/mgc.go#L5-L86).
Brief global pauses change phases. The runtime stops individual goroutines
to scan their stacks. Its [hybrid write barrier](https://github.com/golang/go/blob/go1.22.2/src/runtime/mbarrier.go#L22-L66)
protects pointers overwritten or published during marking and avoids
rescanning every stack at mark termination. A Ruby runtime with native
extensions and conservative roots needs separate guarantees for every way
a pointer can enter the graph.

The [Go pacer](https://go.dev/doc/gc-guide) starts with a heap target of
`live + (live + roots) × GOGC / 100`, subject to a minimum and the memory
limit. Go budgets background marking CPU and charges some work to
allocating goroutines when marking falls behind. `GOMEMLIMIT` applies to
runtime-managed memory (`Sys - HeapReleased`). JDGC's soft limit samples
process RSS.

[Green Tea](https://go.dev/blog/greenteagc), the default starting in
[Go 1.26](https://go.dev/doc/go1.26), queues spans so nearby small objects
can be [scanned together](https://github.com/golang/go/blob/go1.27.5/src/runtime/mgcmark_greenteagc.go#L5-L86).
Separate mark and scan bits let the collector process newly discovered
objects in batches. Go's authors observed about 10% less GC time on many
workloads. JDGC uses its own line layout, bitmap checks and remembered
sets.

The fastest collector depends on the metric and heap headroom. In
[Cai et al., ISPASS 2022, tables VI, VII and X](https://arxiv.org/pdf/2112.07880#page=7),
Parallel GC gave the best throughput over much of the tested heap range
on JDK 17. At 2.4 times G1's minimum heap the share of time in pauses was
2.1% for Parallel, 1.6% for G1, 0.2% for Shenandoah and 0.1% for ZGC.
Parallel uses multiple workers during global pauses. ZGC moves work such
as [stack processing](https://openjdk.org/jeps/376) out of global pauses
and uses [pointer metadata and barriers](https://openjdk.org/jeps/439)
for concurrent relocation. Those historical Java results measure different
programs and cannot rank Go or JDGC.

## Measurements on December 18, 2026

All four Rails configurations ran on the same x86-64 Linux machine (EC2 c7i.8xlarge).
The benchmark ran on four reserved physical cores including their SMT
siblings. The runner serialized trials with [quiet.sh](../tools/quiet.sh).
Unless marked as individual runs, each result is a median of three trials.
For p99 and maximum we take the median of the three per-run values.
Small differences can reflect run-to-run variation.

The comparison uses a [previous PGO build](https://github.com/kleeedolinux/jdruby/commit/197edf616948ea99c825c806d32280ad7448ea77)
and a fresh build trained on the generated app’s tests and read-only author
routes. The measured mixed workload uses posts. The comparison covers all
changes to the runtime and libraries between the builds.

| Linux binary | SHA-256 |
|---|---|
| Previous PGO | `01e88e2770b52feb5eeefe376adb30826582fd24d38c5c260f6b66dde310c6e9` |
| Current PGO | `03881aa0d3cf36ebdd0e36261231a0717843e8935c796c30fcc7399c435a7262` |

### Rails 8.1 development server

[Six clients](../tools/rails_load.rb) used persistent local connections,
four GETs per POST, a 20-second warm-up and 20 seconds of measured traffic.
Each trial started with the same migrated database. Round zero primed the
per-build caches. The remaining rounds rotated the starting implementation.
All measured responses were successful. Request p99 uses the nearest rank
over completed HTTP round trips. The peak is the server’s Linux `VmHWM`.

| Build | Requests/s | Per-run requests/s | HTTP p99 (ms) | Peak RSS (MiB) |
|---|---:|---|---:|---:|
| JDRuby 197edf6 | 74.4 | 74.4, 75.4, 72.9 | 202.65 | 241 |
| JDRuby with these changes | 72.8 | 74.6, 72.8, 71.2 | 208.24 | 220 |
| CRuby 4.0.9 + YJIT | 67.8 | 67.8, 67.2, 68.9 | 225.83 | 199 |
| CRuby 4.0.9 | 44.4 | 44.6, 44.4, 43.8 | 338.09 | 151 |

JDGC statistics span the server process, including startup and warm-up.
The harness takes two explicit heap samples. The longest pauses in these
runs were those walks. Their cost appears in the overall distribution.

| Build | Pauses | All p99 (ms) | Young p99 (ms) | All max (ms) | Sum of pauses (ms) |
|---|---:|---:|---:|---:|---:|
| JDRuby 197edf6 | 7410 | 0.701 | 0.691 | 7.011 | 1122.3 |
| JDRuby with these changes | 16793 | 0.494 | 0.498 | 3.742 | 1064.0 |

In this workload the current build used 21 MiB less peak memory and cut
pause p99 by 30%. The median request rate fell by 2.2% and HTTP p99
increased by 5.59 ms. Each trial runs for a fixed time, so the number
of posts created and the size of subsequent responses vary with throughput.

### Live graph and mutation workload

The [Ruby](../bench/gc/latency.rb) and [Go](../bench/gc/latency.go) programs
build `1,640 × LIVE_MB` nodes, allocate short-lived tuples, update a
4,096-entry ring and store new objects into old ones for 4,000 iterations.
The implementations have different object layouts. `LIVE_MB` scales the
input. Iteration times cover the mutation loop. The pause histograms also
include building the graph. The order rotates across trials.

| LIVE_MB | Build | Pauses | Pause p99 (ms) | Pause max (ms) | Iteration p99 (ms) | Iteration max (ms) | RSS (MiB) |
|---:|---|---:|---:|---:|---:|---:|---:|
| 500 | JDRuby 197edf6 | 1665 | 0.336 | 2.123 | 0.287 | 10.484 | 552.1 |
| 500 | JDRuby with these changes | 5493 | 0.068 | 0.385 | 0.171 | 7.498 | 524.7 |
| 500 | Go 1.27.5 | 18 | &lt;0.229376 | &lt;0.229376 | 0.048 | 0.212 | 678.2 |
| 2000 | JDRuby 197edf6 | 4960 | 0.337 | 1.876 | 1.308 | 171.614 | 2023.6 |
| 2000 | JDRuby with these changes | 22210 | 0.068 | 0.442 | 0.219 | 8.565 | 1920.8 |
| 2000 | Go 1.27.5 | 22 | &lt;0.229376 | &lt;0.229376 | 0.051 | 0.136 | 2482.3 |

The numeric checksum and graph traversal agreed in every run. The pairs
were `12211488 / 15937484` at 500 and `4841280 / 11966748` at 2000. Go reports
upper bounds from the `/sched/pauses/total/gc:seconds` histogram. With
fewer than 100 pauses in a run, its p99 and maximum land in the same
bucket. JDGC times each pause and takes many more short slices. Compare
the iteration times to see how much latency the application experiences.

### Work outside pauses

The current build reports a separate counter for forced completion and
a timer for individual sweep and trimming batches. These per-run numbers
include startup. They exclude the rest of the allocation path.

| Workload | Longest batch per run (ms) | Forced drains per run |
|---|---:|---:|
| 500 | 0.037, 0.037, 0.036 | 0, 0, 0 |
| 2000 | 0.055, 0.051, 0.055 | 0, 0, 0 |
| Rails | 0.463, 0.841, 0.775 | 0, 0, 0 |

The longest individual iteration across the three trials at `LIVE_MB=2000`
was 90.885 ms on the current build and 621.518 ms on the previous build.
The run with the longest iteration on the current build had a maximum
recorded pause of 0.516 ms. No single timed pause or sweep batch accounts
for that outlier. The timing data do not identify its cause.

At 500 and 2000, iteration p99 on the current build was respectively
3.6 and 4.3 times the Go value. These figures include language and
runtime costs. They cannot isolate the time spent in either collector.

### Reproducing the comparison

The Rails runner uses the prepared app, gems, standard library and
reserved CPU set described in the [Rails benchmarks](../bench/rails/).
Set `PREVIOUS` to the directory containing the previous PGO executable
and its own `lib` and native extensions. Use the same CPU set for the
Go and JDRuby runs. On this host `tools/quiet.sh` sets CPU affinity.
Use a new output directory for each comparison.

```bash
bash tools/pgo.sh "$PWD/target/current/jdruby" bash bench/rails/train.sh
cp -a lib target/current/
JDRUBY_GC_STATS=1 bash bench/rails/compare.sh target/rails-trials \
  before="$PREVIOUS/jdruby" after="$PWD/target/current/jdruby" yjit cruby

go build -o target/gc-go bench/gc/latency.go
for size in 500 2000; do
  run_on_cpus=(bash tools/quiet.sh env LIVE_MB="$size" ITERS=4000)
  for run in 0 1 2; do
    builds=("$PREVIOUS" "$PWD/target/current" go)
    for i in 0 1 2; do
      build=${builds[(run+i)%3]}
      if [ "$build" = go ]; then
        "${run_on_cpus[@]}" /usr/bin/time -f "rss_kib=%M" target/gc-go
      else
        "${run_on_cpus[@]}" JDRUBY_GC_STATS=1 \
          JDRUBY_LIB="$build/lib:$HOME/jdruby/stdlib-4.0" \
          /usr/bin/time -f "rss_kib=%M" "$build/jdruby" bench/gc/latency.rb
      fi
    done
  done
done
```
