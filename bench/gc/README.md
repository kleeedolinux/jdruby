# GC latency benchmarks

See [JDGC timing, memory and safety](../../docs/jdgc.md) for the current
defaults, the comparison with Go and the Rails measurements. The numbered
rounds below preserve the configuration and results of each earlier build.

* `latency.rb` — builds `LIVE_MB` of long-lived data (linked nodes, arrays of
  arrays, small hashes, ~60-byte strings; one unit is ~640 bytes live in JDGC),
  then runs `ITERS` iterations that allocate short-lived garbage, replace
  medium-lived objects in a 4096-slot ring and store young objects into random
  old ones (write-barrier traffic). Every iteration and every 64-unit build
  chunk is timed, so a pause shows up as a long iteration in any
  implementation. Prints p50/p99/p999/max iteration time, the longest build
  chunk, and a checksum (must match CRuby).
* `latency.go` runs the same logical graph and mutations in Go. Compare
  both checksums before comparing iteration times. The Go pause numbers
  are upper bounds from `/sched/pauses/total/gc:seconds` histogram buckets.
* `run.sh <binary> [MB...]` — runs `latency.rb` at 500/2000/4000 MB with
  `JDRUBY_GC_STATS=1` and reports peak RSS.
* `roots.rb` — loads rubygems and defines `CLASSES` classes (methods, ivars,
  constants) and as many symbols, then allocates: pause cost vs root-table size.
* `net.sh <binary> [loops]` — the GC correctness net (conformance normal and
  under `JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1`, stdlib under stress+verify,
  C API under stress, GC unit tests looped in debug and release).

`JDRUBY_GC_STATS=1` prints, at exit: counters, a pause histogram (count, p50,
p99, max, total) for all pauses and per kind (`young` = stop-the-world young
collection; `clear`/`mark`/`term` = slices of an incremental full cycle;
`sync` = explicit `GC.start`), cumulative time per phase (`stop` = reaching
the safepoint, `remset`, `roots` = root providers, `stacks` = conservative
stack scan, `mark`, `weak`, `sweep` = in-pause sweep work, `clear` = mark
clearing, `lazy_sweep` = sweeping on allocation slow paths, outside pauses),
mutator utilisation (1 - pause/wall) and allocation rate.
The default incremental work budget is 40 µs (`JDRUBY_GC_SLICE_US`).
`JDRUBY_GC_SLICE_KB=0` schedules the next slice on an allocation slow
path. Positive values request a gap in KiB. The `all` distribution
includes explicit heap walks, labelled `walk` in the breakdown. With
statistics enabled the histogram covers up to the latest 131,072 pauses.
Use `JDRUBY_GC_PAUSE_LIMIT_US` to log individual long pauses.

## Results (box, 32 vCPU shared, load 30-90; release builds)

Numbers are from single runs on a noisy shared box; compare within a row.

### Before: stop-the-world generational JDGC (baseline binary)

| live | iter p99 | iter max | longest build chunk | GC max pause | GC total pause | RSS |
|------|----------|----------|---------------------|--------------|----------------|-----|
| 0.5 GB | 5.03 ms | 8.60 ms | 118.7 ms | 118.6 ms | 1197 ms (149 young, 3 full) | 856 MB |
| 2 GB | 5.66 ms | 9.93 ms | 1096.6 ms | 1096.5 ms | 5720 ms (501 young, 5 full) | 3076 MB |
| 4 GB | 9.62 ms | 21.2 ms | 1203.2 ms | 1203.1 ms | 13101 ms (975 young, 5 full) | 6022 MB |

### CRuby 4.0.9 (same program)

| live | iter p99 | iter max | longest build chunk | RSS |
|------|----------|----------|---------------------|-----|
| 0.5 GB | 0.31 ms | 159.3 ms | 218.8 ms | 512 MB |
| 2 GB | 0.36 ms | 0.60 ms | 748.3 ms | 1873 MB |
| 4 GB | 0.33 ms | 1.11 ms | 1346.8 ms | 3562 MB |

### After: lazy sweep + incremental full cycles + pause-targeted young space

| live | iter p99 | iter max | longest build chunk | GC pause p50 / p99 / max | GC total pause | mutator util | RSS |
|------|----------|----------|---------------------|--------------------------|----------------|--------------|-----|
| 0.5 GB | 0.55 ms | 0.83 ms | 8.5 ms | 0.19 / 0.45 / 0.50 ms | 360 ms (1374 young, 3 full = 318 slices) | 89.6% | 896 MB |
| 2 GB | 0.61 ms | 0.72 ms | 67.2 ms | 0.30 / 0.59 / 1.07 ms | 2371 ms (5745 young, 4 full = 1942 slices) | 71.8% | 3112 MB |
| 4 GB | 0.38 ms | 0.80 ms | 65.6 ms | 0.32 / 1.13 / 3.08 ms | 6371 ms (9533 young, 4 full = 6568 slices) | 58.4% | 6266 MB |

Per kind at 4 GB: young p99 1.18 ms (max 1.91), clear p99 0.32, mark p99 0.73
(max 3.08), term p99 0.29 ms. Phase totals at 4 GB (ms): remset 3772,
mark 1962, clear 398, stacks 171, roots 11, lazy_sweep 972 (outside pauses).
What still scales at 4 GB is the remembered set: the benchmark's `chunks`
Array (100k elements, appended to during the build) is remembered on every
append and retraced whole in every young pause and every slice. Card marking
(needs the slot address in the barrier) is the fix; see collect.rs docs.

"Longest build chunk" now is allocation slow paths sweeping lazily and the
assist ramp, not a pause (the GC's own max pause is listed separately).

### Correctness net (`net.sh`, new binary)

* tests/lang under `JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1`: failures are the
  same files that fail without stress on the current shared tree (eval/binding).
* tests/stdlib under stress+verify: 3 diffs vs CRuby (date_time, erb,
  net_http), each byte-identical to the non-stress run (not GC).
* tests/capi under stress: 6/6.
* jdruby-gc unit tests x30 debug + x30 release: 0 failures (includes
  incremental cycles with concurrent graph mutation, new objects stored into
  black/big objects, weak slots; every collection verified in tests).
* `16_gc_stress/alloc_churn.rb` under stress+verify: 33359 young collections,
  16678 incremental full cycles (349498 slices), 50037 verifier passes, no miss.
* With `JDGC_TEST_DROP_BARRIER=1` (barriers dropped on purpose) the
  incremental unit test aborts in the verifier, so misses are detected.

### Root tables (`roots.rb`, rubygems loaded)

| classes | before: worst 100-iteration gap | after: worst gap | after: young pauses p50 / p99 / max | root providers per pause |
|---------|------------------|-----------------|---------------------|-----|
| 100 | 2.26 ms | 0.46 ms | 0.011 / 0.43 / 0.43 ms | ~7 us |
| 5000 | 6.08 ms | 0.32 ms | 0.50 / 1.39 / 1.39 ms | ~8 us |

Root providers stay cheap with 5000 classes (classes are traced through
constants, not through a root table; only core classes, globals and
thread roots are providers). The 5000-class pauses are survivors of the
class-definition phase (young marking), bounded by the young-space controller.

### bench/kernels (in-run JDGC stats, same box)

| | young / full | GC total pause | GC max pause |
|-|--------------|----------------|--------------|
| binary_trees before | 197 / 2 | 155 ms | 20.2 ms |
| binary_trees after | 693 / 4 | 201 ms | 0.65 ms |

Allocation fast path is unchanged (TLS load, bump, limit check, two bitmap
bits, header store; ~6 ns per 40-byte object). Wall-clock comparisons of
the two binaries are not meaningful on the current tree: the newer codegen
emits 7x more IR for binary_trees (JDRUBY_CGTIME: 2.0 s compile vs 0.22 s).
binary_trees heap: the GC heap grows to ~90-110 MB (live ~30 MB) because no
young collection runs while a full cycle is in progress; `JDRUBY_GC_OLD_GROWTH=200
JDRUBY_GC_SLICE_KB=64` gives 66 MB heap / 157 MB RSS at ~25% more pause time.
About 74 MB of RSS is the process before any Ruby allocation (`puts 1`:
LLVM, runtime, core boot).

## Round 3 (rt6): card marking, lazy end bits, small hashes

New tools: `sweep.sh <binary>` (OLD_GROWTH x SLICE_KB curve over latency.rb,
binary_trees, string_build), `rss.sh <bin>...` (peak RSS of every bench/
program side by side); `JDRUBY_GC_STATS=1` also prints a heap census
(blocks free/partial/full, used-line bytes vs object bytes = line
fragmentation, large-object bytes, card prefixes).

Changes: slot-aware barrier `jdruby_gc::write_barrier_slot` /
`remember_slots` with one card byte per 512 bytes in front of every large
object; GcVec (Array storage) stores, `ary_push`, `ary_set` use it, and
element moves (insert/remove/drain/retain) dirty the moved range; young
pauses that trace an old large slice card aging referents instead of
re-remembering the owner. Allocation fast path sets only the start bit (end
bits derived at region close). Hash tables with <= 8 entries have no index.

string_build (the "regression"): it was GC, not compile time: remset phase
889 ms -> 94 ms, wall 1.41 s -> 0.37 s, mutator utilisation 32% -> 61%. The
rest is core `array.rs:get` reading through the mutable `ary()` accessor
(remembers the whole Array per element read; asked std3/spec to use
`ary_ref`). binary_trees: GC was not the cause (compile time; cg5 fixed).

Still open at 4 GB: compiled `a << x` / `a[i] = x` call
`jd_rt_write_barrier(owner)`, which remembers the whole Array (the 100k
`chunks` array is retraced in every young pause and marking slice: remset
phase 4.9 s, mark-slice max 4 ms). `jd_rt_write_barrier_slot` exists in the
runtime; codegen has to call it (requested from cg5).

## Round 4 (rt7): slot barrier in compiled code, hash storage in the heap

Changes: compiled `a << x` / `a[i] = x` call `jd_rt_write_barrier_slot`;
growing the large buffer of an old Array/Hash makes the buffer old and
copies its cards (`adopt_buffer`) instead of remembering the owner; dirty
cards and big retraced slices become budgeted ranges in marking slices;
Hash entries (24 bytes, was 32) live in a GC buffer or inline in the Hash
object (<= 8 entries, hash literals sized exactly), buckets in a GC array,
no malloc and no finalizer for Hash; inline TLAB allocation for compiled
`Class#new` (`@jd_alloc_obj`); `JDRUBY_GC_TRACE_US` pause tracing; pause
histogram in thread CPU time (`JDRUBY_GC_STATS`, line `pauses cpu`).

latency.rb, box load 11-17 (base = rt6's binary, same run):

| live | base p50/p99/max | new p50/p99/max (cpu-time max) | util base -> new | RSS base -> new | CRuby RSS |
|------|------------------|---------------------|-------------------|-----------------|-----------|
| 0.5 GB | 0.192/0.323/0.544 | 0.207/0.324/0.428 (0.420) | 82.2 -> 80.5% | 767 -> 713 MB | 512 |
| 2 GB | 0.279/0.368/0.775 | 0.191/0.321/1.073 (1.072) | 64.5 -> 72.8% | 2726 -> 2535 MB | 1873 |
| 4 GB | 0.326/0.948/2.772 | 0.237/0.326/2.034 (2.033) | 41.7 -> 67.5% | 5537 -> 4976 MB | 3562 |

4 GB remset phase 5644 ms -> ~80 ms. The remaining maxima are young pauses
that retrace a big Array remembered whole by a core read path
(`ary()` in array.rs: `len`/`get` fixed, `a_sort`, `:478` and others still
open); `JDRUBY_GC_TRACE_US=1000` prints their backtraces. Pauses of ~3.2 ms
seen on a loaded box (load 40+) are the OS descheduling the collector
(nivcsw=1, cpu-time histogram shows no such pause).

`JDRUBY_GC_OLD_GROWTH=200` was tried: no RSS gain at 2/4 GB, worse at
0.5 GB (860 MB) and long assist stalls (iteration max 42-70 ms): 300 stays.

Hashes (`bench/gc/probe/mem.rb`, 1M live 3-entry hashes): RSS 349 -> 291 MB
(CRuby 212); `hash_ops` 285 -> 221 MB. Still scaling with heap size: line
fragmentation (17-20% of used lines are not objects: survivors interleaved
with dead temporaries, nothing moves) and heap growth to 3x survivors
between full cycles.

## Round 5 (rt8): verifier race, root lists, buffer retirement

Fixes: (1) the debug-build verifier abort in `multi_thread_stress` (~3 in
80 runs) was the collecting thread scanning its own stack live from its
pause-time `sp`: GC code reuses that window during the pause (locals of
`Index::find` hold the start of a dead young large object), so `verify()`
saw a root the collection never saw. Every scan of the collector's thread
now reads a pause-start copy of the 64 KB above `sp`
(`collect.rs` `snapshot_own_stack`); 300/300 debug runs clean, regression
test `collector_stack_window_is_snapshotted`. (2) `ary()` no longer
remembers the Array: raw slice access (`DerefMut`, `as_mut_ptr_raw`)
remembers the owner instead, so read paths cannot dirty big Arrays.
(3) young pauses skip the prefix of `Thread::temps`/`roots` that already
pointed to old objects (`Visitor::is_old`): `String#split` of 400k lines
pushed 400k temps and every young pause rescanned them (string_build roots
phase 44 ms -> 4.4 ms, GC total 79 -> 39 ms, wall 0.33 -> 0.27 s).
(4) `retire_buffer`: an old large Array/String/Hash buffer replaced by
growth is freed by the next young collection unless pinned by a
conservative root or named by a card entry (was: kept until a full cycle).

latency.rb, release, three runs each, box load 16-28 (NOT quiet: the box
never went below 12 this session; descheduling shows as `descheduled>0.5ms`).
JDRuby pause = JDGC stop-the-world pause (wall; cpu-time max in brackets);
util = JDGC mutator utilisation (whole run). CRuby 4.0.9: util from
`GC.stat(:time)` over the whole run (`GC_PROFILE=1`), pauses are not
observable separately (GC::Profiler times whole incremental majors), so the
like-for-like pause proxy for both is the iteration time max.

| live | JDRuby pause p50/p99/max (cpu max) | JDRuby iter p99 / max | JDRuby util | JDRuby RSS | CRuby iter p99 / max | CRuby util | CRuby RSS |
|------|-----------------------------|---------------|-------------|------------|---------------|------------|-----------|
| 0.5 GB | 0.212/0.325/1.202 (0.648), 0.204/0.323/0.448 (0.441), 0.200/0.348/1.064 (0.589) | 0.50-0.56 / 0.72-1.75 ms | 84.9 / 82.4 / 82.2% | 710 MB | 0.29-0.31 / 140-150 ms | 67.3 / 64.5 / 66.3% | 511 MB |
| 2 GB | 0.205/0.320/0.604 (0.595), 0.215/0.326/0.595 (0.593), 0.199/0.372/3.331 (0.629) | 0.49-0.56 / 0.72-3.58 ms | 75.3 / 73.3 / 74.3% | 2535 MB | 0.25-0.41 / 0.42-1.02 ms | 62.4 / 62.9 / 62.8% | 1872 MB |
| 4 GB | 0.225/0.325/0.760 (0.757), 0.238/0.330/1.034 (0.725), 0.243/0.335/3.313 (1.529) | 0.40-0.49 / 0.68-0.82 ms | 68.9 / 69.3 / 69.7% | 4973-5151 MB | 0.16-0.30 / 0.30-3.20 ms | 60.0 / 60.6 / 62.5% | 3565 MB |

Wall maxima above ~0.8 ms coincide with `descheduled>0.5ms` > 0 (cpu-time
max stays <= 0.76 ms except one 1.53 ms at load 25). JDRuby spends less of
the run in GC than CRuby at every size, but its iteration p99 is ~2x
CRuby's (a ~0.2-0.3 ms young pause lands in about 1% of iterations; CRuby's
minor GCs are rarer). At 4 GB, `JDRUBY_GC_OLD_GROWTH` 300/200/150 gave RSS
5250/4767/5180 MB at load 38-46 (heap_mb 4409/4259/4333): the heap is
filled by the build phase (all live), not by growth slack; line
fragmentation 15-17%. Without moving objects RSS stays ~1.4x CRuby's.

Bench RSS (MB, peak, single runs, same box; before = this round without
`retire_buffer`, after = with it; Round 4 measured 246/217/204/210/100):
array_ops 262 -> 240, hash_ops 227 -> 222, binary_trees 206 -> 205,
string_build 208 -> 206, nbody 101 -> 101: within noise except array_ops. nbody
allocates 1 MB of GC heap: ~100 MB of every run is outside JDGC (libLLVM,
compiler); binary_trees peaks at heap_mb 105 for 33-39 MB live (3x growth).

Build profiles (`bench.py --runs 3`, box load ~17-22, same tree; `release`
= thin LTO, 16 CGUs; `dist` = fat LTO, 1 CGU, line tables; `pgo` = dist +
`tools/pgo.sh`, trained on bench/ tiers 0/1 + tests/lang tier 0). Sum of
the 15 benchmark times: interpreter (`JDRUBY_TIER=0`) 40.52 / 35.96 / 30.77 s
(dist -11%, pgo -24%); tiered default 7.48 / 7.10 / 6.81 s (-5% / -9%;
loop_int and method_call were slower in both dist and pgo, 0.13 -> 0.21 s
and 0.27 -> 0.41 s, unexplained at this load). Binary 49.9 / 37.4 / 33.0 MB.
Build: dist 117 s, pgo 148-223 s (both at -j6). conform 165/165 tiers 0/1
for all three. `tools/pgo.sh` must use the toolchain's `llvm-profdata`
(rustc's LLVM 23; llvm-profdata-18 rejects the raw profiles).

## Round 5 (rt9): evacuation machinery, opt-in

**API (landed, all crates).** `Visitor::visit(Value)` is gone. Precise
references are visited by slot: `visit_slot(&mut Value)`, `visit_slice` /
`visit_pairs` (`*mut Value`), `visit_derived(&mut ptr, off)` for interior
data pointers (GcVec `ptr`, Hash `ent`/`idx` -> buffer + 24). `visit_value(v)`
is a precise visit of a copy that cannot be updated: it pins the object for
the cycle (used by C `rb_gc_mark`, `rb_gc_register_*`, class tables, root
lists whose Values are also held elsewhere: `th.roots/temps`, fstrings,
`vm.roots`). `Payload::trace` takes `&mut self`. Conservative visits are
unchanged and pin.

**Pinning.** Per cycle (`GC_PINNED`): conservative roots (stacks, registers,
frames, fiber stacks, collector snapshot), `visit_value`, non-heap slots of
traced objects (Box payloads: their memory may be reallocated before the
cycle ends), card ranges and non-Value words of hash ranges. Permanent
(`GC_NOMOVE`, bit 15, `jdruby_gc::pin_permanent`): receiver and arguments of
every C method call (capi method.rs `expose`), `RSTRING_PTR`/
`rb_string_value_ptr`/`RARRAY_PTR` (object and buffer),
`rb_gc_register_mark_object`, identity-hashed keys (hash.rs `key_hash`,
`Kernel#hash`), `object_id` (table keyed by address). Never moved by kind:
everything except Object, Float, Bignum, Range, Array, String, Hash and the
ABUF/SBUF/HBUF/HIDX/IVBUF buffers (runtime obj.rs `install_move_hooks`);
plus objects with `FL_FINALIZE` or `FL_EXIVAR`. Weak slots follow forwarding.

**Algorithm (collect.rs).** Candidates = blocks whose live bytes at the last
sweep are below `JDRUBY_GC_EVAC_PCT` (50) of the data area, emptiest first,
up to the cycle budget; chosen when marking starts (TLABs retired, blocks
leave the allocator lists). Candidates are marked in the bitmap only, so
the unchanged write barrier treats them as white: storing one into a black
object retraces that object and records the slot; stores into marked
candidates are caught by retracing all marked candidates at each
termination attempt. Slots into candidates are recorded while tracing (heap
slots for the whole cycle; root-provider slots only in the pause that
recorded them). In the terminating pause (stop-the-world) unpinned live
candidates are copied to recyclable/free blocks, the old header becomes a
forwarding header (`FWD`), recorded slots are patched (slots inside moved
objects are translated to the copy). `GC.start` runs the whole cycle in one
pause and also updates payload slots. Invariant: the mutator never sees a
forwarding header (no read barrier needed). Verifier
(`JDRUBY_GC_VERIFY=1`) aborts on any precise or conservative reference to a
forwarded object. Unit test `evacuation_moves_and_updates_slots`.

**Status: off by default** (`JDRUBY_GC_EVAC_KB=<per-cycle KB>` enables it;
`JDRUBY_GC_EVAC_KINDS=5,7` restricts kinds for bisecting). Open bug:
`cd tests/lang/15_io_file; JDRUBY_TIER=2 JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1
JDRUBY_GC_EVAC_PCT=100 JDRUBY_GC_EVAC_KB=65536 jdruby $PWD/file_more.rb
</dev/null` segfaults 3/3 (in `class::find_method` -> `mcache.clear()`,
reached from `Module#private` during a `require`), also with
`JDRUBY_GC_EVAC_KINDS=99` (nothing movable): the fault is in candidate
selection / bitmap-only marking / candidate retrace, not in copying. With
evacuation off it passes. conform 169/169 tiers 0/1/2 with aggressive
evacuation except that file (tiers 1/2) and timeouts under load.

**Measured (box load 18-30).** 500 MB latency bench: no candidate at
PCT 50/75 (blocks are 75-90% full; line fragmentation 18% is spread
evenly). PCT 90 / 4 MB: 155k objects (11.9 MB) moved, term pause 15-18 ms,
RSS 713 MB (unchanged). PCT 90 / 64 MB: 1.23M objects (96 MB) moved in 420
ms (~230 MB/s, dominated by per-slot `Index::find`), RSS 713 -> 690 MB.
Small programs: binary_trees has 0 candidates (blocks are full or free:
1947 free + 1925 full blocks at exit, 221 MB RSS), hash_ops/array_ops
1-5 candidates. So bounded evacuation does not address the RSS gap: at
0.5-4 GB it is pacing (heap 541 MB for ~200-240 MB marked, old growth
300%), for small programs retained free blocks + ~100 MB outside JDGC.

## Round 6 (rt10): two rooting holes, pacer, mapped chunks, page release

**Bundler / `rails new` heap confusion (root cause).** `Enumerable#flat_map`
(jdruby-core enumerable.rs) did `for e in ary(x).clone() { ary_push(out, e) }`
on each block result `x`; `x` is dead in a register after the copy, so its
fresh elements (Bundler `SpecGroup#dependencies` =
`@specs.flat_map(&:expanded_dependencies)`: the metadata `Gem::Dependency`
objects) were referenced only by the Rust heap copy, and the push that grew
`out` collected them: dangling pointers in the result Array, then a SEGV in
`find_method` or a String in their place. Fix, class-wide: `GcVec::clone`,
`split_off` and `drain` root the copied Values on the temps net while a
builtin runs (runtime buf.rs `root_snapshot`). Test: runtime
`builtin_snapshot_of_dead_array_is_rooted` (fails without). Second hole,
found on the way: fiber/green-thread switches shared the temps/roots lists,
so the resumer's builtin returning truncated the entries of a coroutine
suspended inside a builtin; now `rooting`/`temps`/`roots` are parked per
context (fiber.rs `Saved`, traced with the Fiber; the root context's from
`coro_roots`; an old Fiber is remembered when its state is parked). Test:
`suspended_coroutine_keeps_builtin_temps` (fails without).
Evidence: `bundle lock` under `JDRUBY_GC_STRESS=1` failed in ~1 of 4-5 runs
(SEGV / check abort, always this Array); with the fix 0 of 32
(`bench/gc/variants.sh`, 8 parallel app copies).

**`JDRUBY_GC_CHECK=1`** (always on in debug builds): every precise reference
must be an object start; otherwise abort with the block state, the holder
(kind, class name, an Array's element classes) and a backtrace. With
`JDRUBY_GC_STRESS=1` it stops at the first GC after a dangling pointer is
stored. The verifier report now prints classes and the mutator backtrace.

**Pacing.** Heap goal = live x growth (at least `initial_heap`, 8 MB), growth
adapted after each full cycle: full-cycle pause time > `gc_cpu_pct` (25%)
of the wall time since the last cycle => +25%, < half of it => -20%, within
[150%, 400%] (`Config::{old_growth_pct (start 200), min/max_growth_pct,
gc_cpu_pct}`; `JDRUBY_GC_OLD_GROWTH=<pct>` fixes it, `JDRUBY_GC_CPU_PCT`
changes the target). Young pauses start the next cycle at `full_trigger` =
goal - bytes allocated during the last cycle (at most half the headroom),
so the heap peaks near the goal. Stats line: `peak_heap_mb`, `growth`.

**Chunks and page release.** Chunks are mmapped directly (Linux), in 2 MiB
pairs with `MADV_HUGEPAGE` (`JDRUBY_GC_THP=0`: 4 KiB pages; 12% slower on
binary_trees from page faults). At the end of every sweep (young or full)
free blocks beyond one young space + the pacer goal (+10%) are released
(`MADV_DONTNEED`) if they were free at the previous trim too
(`trim_free`; `JDRUBY_GC_RETAIN_KB` overrides).

**Measured (box load 15-25).** Small programs, peak RSS MB (base -> now),
`bench/gc/small.sh`: binary_trees 213-216 -> 159-173 (peak GC heap 120 ->
75-89 MB, utilisation 75% -> 72-74%), array_ops 252-258 -> 208-242,
hash_ops 203-209 -> 203-209, string_build 195-209 -> 197-212 (these three
are bound by the ~90 MB outside JDGC: `-e 1` is 58 MB RSS, 53 MB of it
libLLVM.so pages; `alloc.rb` with a 1 MB GC heap is 91-97 MB).
Latency bench (`run.sh`, base -> now): 0.5 GB RSS 731 -> 664 MB, pause p99
0.352 -> 0.330 ms, utilisation 74.1 -> 74.7%; 2 GB 2558 -> 2388 MB, p99
0.338 -> 0.323, 68.5 -> 66.8%; 4 GB 4995 -> 4378 MB, p99 0.335 -> 0.330,
64.9 -> 67.1%. The bench's heap is still its build-phase peak (~1.07x of
JDRuby live): it ends before steady-state pacing matters.

**Evacuation**: still opt-in. The Round 5 repro does not fail any more (0 of
~80 runs with the old and the new binary after the first burst); conform
with `EVAC_PCT=100 EVAC_KB=65536` + stress + verify + check: only stress
timeouts. Not turned on: no measured RSS gain on these programs (see above).

## Round 7 (rt11): young-collection cost, small-heap pacing, heap walk

binary_trees GC time (pauses + lazy sweep): 241 + 82 = 323 ms (main's
measurement before this round) -> 105 + 34 = 139 ms; young collections
761 -> ~360; wall at par with YJIT (interleaved best-of-11, load 14-16:
0.529 vs 0.561 s min, 0.580 vs 0.573 s median; with every collection
pushed out, `JDRUBY_GC_HEAP_MB=3000 JDRUBY_GC_YOUNG_MB=1500`, 0.528 s: the
rest of the gap is mutator / compiled code). Changes, each measured on
binary_trees:

* **Adaptive tenuring** (collect.rs `adapt_tenure`, `Heap::tenure_all`):
  a young collection that traced more than half of the objects allocated
  since the previous one makes the next one promote first-time survivors
  instead of aging them (aging marked a big structure under construction in
  two pauses); aging resumes below a quarter. Young pause total 113 -> 66 ms,
  lazy sweep 50 -> 38 ms. `JDRUBY_GC_TENURE=0` turns it off (0.645 vs
  0.580 s median).
* **Sweep without header reads** (`sweep_block(b, hdr)`, `Heap::sweep_aged`):
  the survivor header is read only if the pending young sweep can hold aged
  objects (or after a full cycle).
* **Clearing walks the mark bitmap** (`clear_block`): only objects with a
  mark bit (= the old objects with `GC_MARK`/`GC_REM`) get their header
  cleared, and only nonzero bitmap words are written (was: every start in
  every block). `JDRUBY_GC_VERIFY` checks the invariant. clear 25 -> 11-14 ms.
* **Young-space cap 4 -> 8 MB** (heap.rs `YOUNG_MAX_DEFAULT`; the pause
  controller still sizes it below that). Trees that live less than the young
  space die there. 16 MB was no faster and doubles the worst young pause
  when survival jumps (string_build split: 5.4 ms at a 14 MB young space).
  `Config::young_pause_ns` / `JDRUBY_GC_YOUNG_US` separates the young pause
  target from the slice target (default: the same 300 us; 500 us made
  binary_trees 0.53 s but the latency bench's p99 0.47 ms, so not used).
* **Small-heap growth floor** (`sweep_done_full`): live < 256 MB => goal >=
  live x 400% (main's decision: >= 300%; 400 measured 0.566-0.598 vs
  0.598-0.618 s for 300). The controller still governs big heaps; an
  explicit `JDRUBY_GC_OLD_GROWTH` is honoured. `SMALL_HEADROOM` (fixed
  live + N MB floor) exists but is 0: it inflates tiny scripts' RSS.
  Release churn: released_blocks 4098 -> 0-160 per run.
* **Known-zero blocks are not cleared again** (block.rs `RF_*`): a block from
  a fresh mapping or with released pages skips the memset of its first hole.

Latency bench (`run.sh`, load 20-25): 0.5 GB p99 0.357 ms (0.328-0.334 at
load 13), RSS 659 MB; 2 GB p99 0.332, 2393 MB; 4 GB p99 0.333, 4385 MB
(Round 6: 664 / 2388 / 4378 MB). bench.py (load 7-23): binary_trees
0.556 vs YJIT 0.544, string_build 0.235 vs 0.259, alloc 0.298 vs 1.863.

**Rooting audit.** `GcVec::to_vec` is now the rooted `clone` (the slice
`to_vec` reached through `Deref` bypassed rt10's `root_snapshot`: every
`ary(x).to_vec()` in jdruby-core); `hash_pairs` roots its snapshot inside
builtins; `Enumerable#min_by(n)/max_by(n)` kept block-result keys only in a
Rust Vec (wrong result under `GC_STRESS` in tier 2, on the old binary too)
and `each_cons` its window: both now in rooted GC Arrays. Test
`builtin_to_vec_and_hash_pairs_snapshots_are_rooted`; repro
`repro/rooting_snapshots.rb`.

**Heap walk** for `ObjectSpace.each_object`: jdruby-gc `heap_objects`
(stop-the-world `walk_heap`, finishes the lazy sweep, skips forwarded
copies), runtime `heap_objects(keep)` (skips Internal/Env/IClass, roots the
result). Test `heap_objects_walk`.

**Soak** (`soak.sh`): conform x10 per tier with `EVAC_PCT=100 EVAC_KB=65536`
+ STRESS + VERIFY + CHECK: 30/30 rounds 175/175. ruby/spec
`core/hash/transform_keys_spec` x200 default and x200 STRESS+CHECK: 0
crashes, every run the same 2 failures + 1 error (semantic).

## Round 8 (rt13): incremental-young barrier hole, pause outliers, memory

**Missed barrier in incremental young collections (rt12's round).** While a
young collection runs over several pauses, the survivors it ages carry
`GC_MARK` (they must look black to the marker) and lose it when it ends.
The barrier tested only "stored value has no `GC_MARK`", so storing an
aging object into an old object that held nothing young, between two
pauses, did not remember the holder; after the collection the object was
young again, referenced only by an unremembered old object, and the next
young collection freed it. rails-new `bundle install` crashed (rc=139) in
3/3 runs at `JDRUBY_GC_THREADS` 0, 1 and 4; `JDRUBY_GC_VERIFY` showed an old
Object ivar -> unmarked `AGED` Array. `write_barrier` / `write_barrier_slot`
now treat a value as old only if it has `GC_MARK` without `GC_AGING` (same
cost; identical outside young collections, where no object has
`GC_AGING`). Test `aging_value_stored_into_old_holder` (aborts in the
verifier without the fix). Repro: `repro/bundle_variants.sh`.

**Pause outliers.** `JDRUBY_GC_TRACE_US` (now also prints termination
attempts, runaway slices and long card entries):
* array_ops (young, 1.0-2.2 ms) and hash_ops (term, 2.9 ms): the "runaway"
  rule (allocation outpacing marking => finish in one unbounded pause)
  fired on single multi-MB buffer allocations. Large-object bytes now count
  1/8 there (collect.rs `runaway_bytes`).
* hash_ops young pauses of 2-3.9 ms: `adopt_buffer` set every card of a
  grown table dirty while a young collection ran, so a fresh 25 MB table was
  card-scanned in full, and the mutator allocating meanwhile tripped the
  young runaway rule. Card bytes are exact during young collections, so they
  are now carried over like outside collections (all-dirty only during
  full-cycle marking).
* `munmap` of freed big buffers is queued and done on the allocation slow
  path in a blocking region (heap.rs `drain_unmaps`), never in a pause.

**Memory.** `JDRUBY_MEM_STATS=1` prints at exit: RSS/HWM split into GC
(resident pages of in-use blocks, young part, retained free blocks, block
and card metadata, large objects; via `mincore`), other anonymous memory
(global allocator, stacks), libLLVM, the executable and other libraries,
plus a live-object census by kind (`bench/gc/mem.sh` runs the set).
* Large objects of >= 1 MiB are mapped directly and unmapped when freed
  (`JDRUBY_GC_LARGE_MAP_KB`): through mimalloc freed multi-MB buffers stayed
  resident (array_ops: 93 MB of other anonymous memory at exit -> 30 MB).
* Replaced buffers are freed while an incremental young collection runs too,
  and buffers replaced during full-cycle marking are unmarked at its
  termination (`Heap::retired_cycle`) instead of surviving to the next
  cycle (hash_ops: 48 MB of old Hash tables at exit -> 0). Test
  `buffer_retired_during_cycle_freed_by_it`.
* Small-heap goal floor: `JDRUBY_GC_SMALL_GROWTH` / `JDRUBY_GC_SMALL_HEADROOM_MB`
  for sizing sweeps (`bench/gc/sizing.sh`); default unchanged (400%):
  200% saves 17-24 MB on binary_trees, but wall differences were inside the
  noise at load 15-30 (the GC-free `alloc` varied +-50%), and Round 7
  measured 300% ~4% slower. `JDRUBY_GC_THP=0` did not lower RSS.
* mimalloc keeps freed memory resident for its purge delay:
  `MIMALLOC_PURGE_DELAY=0` string_build 196 -> 161 MB, binary_trees non-GC
  anon 23 -> 15 MB; `MIMALLOC_ARENA_EAGER_COMMIT=0` binary_trees non-GC anon
  -> 7.8 MB (CLI crate, asked main).

Exit decomposition (MB, `mem.sh`, before = start of round, after = final):

| program | RSS before | RSS after (HWM) | GC heap after | large | non-GC anon | LLVM |
|---|---|---|---|---|---|---|
| binary_trees | 163 | 167 (167) | 80 | 0 | 23 | 51 |
| array_ops | 255 | 176 (212) | 81 | 80 | 32 | 52 |
| hash_ops | 231 | 172 (217) | 80 | 72 | 29 | 52 |
| string_build | 202 | 198 (198) | 65 | 19 | 72 | 50 |

Live census (third header word = `RBasic::ivars`, 8 bytes per object):
binary_trees 1.33 M Arrays at exit (10.2 MB of 80 MB GC heap in that word),
string_build 0.80 M Strings (6.1 MB), latency bench 0.5 GB: 5.2 M objects
(39.7 MB of 586 MB). Moving the spill pointer out of non-Object kinds (side
table + `FL_EXIVAR` bit, as CRuby's generic ivars) saves that; it changes
every `GCVEC_OFFSET`/`HD_OFFSET`/`OBJ_SLOTS_OFFSET` user in codegen (cg15).

Pauses (`pauses.sh`, load 28): max <= 0.41 ms on every program in
bench/micro and bench/kernels (was hash_ops 2.92, array_ops 1.04).
Latency bench: 0.5 GB p99 0.356 ms (Round 7 0.357), RSS 706-800 MB (659);
2 GB p99 0.343 (0.332), 2219 MB (2393).

## Round 9 (rt21): large buffers grow in place, cycle assist, live size, old factor 150

Measured first (`JDRUBY_GC_MEMLOG=1`: one line per young collection, full-cycle
start and full-sweep end with blocks / free / released / used lines / large /
young large / retired / live; scripts `rt21_mem.sh`, `rt21_server.sh`,
`rt21_ab.sh` (Rails A/B with the GC heap resident averaged from those lines),
`rt21_benchab.sh`, `rt21_variants.sh`, `rt21_gate.sh`). Findings:

* hash_ops / array_ops: a full cycle ran for most of the program (hash_ops
  17..609 ms on 26 slices of 300 us: slices only come with slow-path
  allocations, and these programs allocate few, large buffers), no young
  collection can run meanwhile, and every regrow held old + new buffer.
* the cycle's live size counted `large_bytes` at the end of the lazy sweep,
  i.e. every large object allocated since (array_ops "live" 63-78 MB).
* Rails: ~20 MB of promoted garbage per full cycle (cycles every ~1.2 s at
  old factor 200%); the block heap stays at ~84 MB resident for ~23 MB live
  (2,000-3,000 partial blocks after each cycle).

Changes (kill switch for all: `JDRUBY_GC_MEM2=0`):

* `grow_large` (heap.rs, lib.rs): mapped large objects reserve 16x their size
  of address space (`MAP_NORESERVE`; untouched pages cost nothing;
  `JDRUBY_GC_LARGE_RESERVE`, `JDRUBY_GC_GROW_IN_PLACE=0`); runtime hash.rs
  (`regrow`, `build_index`) and buf.rs (`grow_exact`) extend a large buffer
  in place (same address, age and cards; no copy, no double footprint). The
  growth counts as allocation and runs `on_slow_path`. Layout:
  `[cards][pad][reserve u64][prefix u64][object]`.
* `cycle_live_large` (collect.rs `cycle_finish` / `sweep_done_full`): live
  size = marked lines + large objects marked by the cycle (`JDRUBY_GC_LIVE_LARGE=0`).
* large-allocation assist (collect.rs `on_slow_path`): a full-cycle slice gets
  +125 us per MB of large objects allocated since the last one, capped at
  450 us (`JDRUBY_GC_ASSIST_US_PER_MB`, `JDRUBY_GC_ASSIST_CAP_US`, `JDRUBY_GC_ASSIST=0`).
* old factor 200 -> 150 (`JDRUBY_GC_OLD_FACTOR`, `JDRUBY_GC_OLD150=0`).

Quiet lane, 3 interleaved rounds, peak RSS MB (before -> after; CRuby+YJIT):
hash_ops 133-138 -> 85-86 (89), array_ops 138-152 -> 114-117 (87),
string_build 76 -> 76 (66), binary_trees 80-94 -> 82-98 (27; noise, no
large objects). Wall: hash_ops 0.83-0.93 -> 0.80 s, array_ops 0.41-0.52 ->
0.37 s. Pause max: array_ops 0.32 -> 1.26 ms with the 2 ms assist cap (now
1 ms, now 450 us: max 0.47 ms, same peak RSS), string_build 0.33 -> 0.68 ms (now 0.47).

Rails server (lane, 3 rounds, 20+20 s, old factor 150 vs 200): GC heap
resident mean over the load phase 71.0/75.0/72.9 vs 83.3/87.4/89.6 MB, peak
RSS 270/282/271 vs 306/301/310 MB, GC time per 20 s window 1604/1703/1688
vs 1501/1557/1533 ms (+9%), young p99 0.78/0.83/0.84 vs 0.79/0.78/0.78 ms,
req/s 44.9/43.9/43.9 vs 44.2/43.6/44.4.

Tried and dropped: promotion only by "promotion" young collections (aged
survivors aged again until 24 or 48 MB were allocated since the last
promotion; no header bit): Rails promoted objects -30..-55%, but GC heap
resident unchanged (old space still fills to old-factor x live before a
cycle), GC time +3..7%; removed. Evacuation (`JDRUBY_GC_EVAC_KB=4096`,
`16384` + `EVAC_PCT=60`) on Rails: no resident gain, termination pauses up
to 44 ms. Young space 16 / 32 MB (single runs off the lane, end state): promoted -25 / -65%, GC time -21 / -51%,
but GC heap resident +15 / +40 MB (the nursery lives in the holes of
thousands of partial blocks).

## Round 10 (rt22): stack objects, address-space limits, Internal sub-kinds, a stale root

* Frame-allocated objects (decision 24958, ABI agreed with yj4 24970/24973):
  `FL_STACK` = bit 23 (lib.rs; `init_stack_obj`, `is_stack_obj`). collect.rs
  `Visitor::mark` -> `stack_obj`: never marked / swept / moved / remembered
  (never `GC_MARK`, so every barrier with a stack owner is a no-op; `in_cand`
  tests the bit before `block_of`), fields traced once per root scan; weak
  slots and `is_alive` treat it as alive. Verifier and `JDRUBY_GC_CHECK`: a heap
  object referring to one aborts with both described (`report_escapes`). Tests
  `stack_objects_are_roots_only`, `stack_object_escape_is_reported`. Inert
  until the runtime sets the bit (yj4, `JDRUBY_STACK_PROC`).
* 16x large reservations: now PROT_NONE + MAP_NORESERVE, the used part
  mprotect'ed RW, `grow_large` commits the new part (refused -> copy growth);
  no reservations when RLIMIT_AS is finite (`JDRUBY_GC_RESERVE_ULIMIT=1` forces);
  a refused mapping drains the unmap queue and collects before OOM. Box,
  bench/gc/rt22_ulimit.rb: `ulimit -v` 1.2 GB / 600 MB: OOM abort before,
  600 MB ok after; 1.2 GB still fails (libLLVM + heap need ~1.15 GB of address
  space at start, not the GC). Test `large_reserve_refused_falls_back`.
  vm.overcommit_memory=2 not tested (needs root on a shared box).
* `JDRUBY_ALLOC_STATS`: Internal split by sub-kind (Int/SBUF, HBUF, HIDX, ABUF ...);
  report also from a libc `atexit` when the runtime's shutdown did not print it.
* binary_trees: ~12.6 MB of its live size is the dead stretch tree, held by one
  stale slot of the live tier-0/1 caller frame until the next call
  (bench/gc/rt22_stale.rb; tier 2 frees it); peak RSS 86 MB with the line,
  61 MB without. Owner: interp/baseline (chat 24986).

## Round 11 (rt23): concurrent old-generation marking (ADR 0004)

`JDRUBY_GC_CONCURRENT=1` (default off): a marker thread (crates/jdruby-gc/src/conc.rs,
`JDRUBY_GC_MARKERS`, default 1) drains the full cycle's grey objects while the
mutators run; slices (`cycle_step`) run only when the markers are out of work
(barrier delta + termination attempt) or the mutator runs away. Design and the
races found on the way (store-buffer fence, fresh objects, buffer slices read
after a fence, header byte discipline): docs/adr/0004-concurrent-old-marking.md.
Census line `JDGC concurrent`. Scripts: `rt23_build.sh` / `rt23_reapply.sh` /
`rt23_apply.py` + `rt23_p*.py` (slot patches), `rt23_ab.sh` / `rt23_server.sh`
(Rails A/B, adds full-cycle wall time and old-cycle pause totals), `rt23_gate.sh`,
`rt23_soak.sh`, `rt23_bench.sh`.

Rails server, quiet lane, 3 interleaved rounds, binary c13 (base = the same slot
sources without the rt23 patches):

| | base | concurrent |
|---|---|---|
| req/s | 46.3 / 46.2 / 45.6 | 45.2 / 44.8 / 45.4 |
| GC time per 20 s window | 1548 / 1526 / 1553 ms | 1406 / 1436 / 1406 ms |
| mutator time in marking slices (whole run) | 785 / 762 / 771 ms | 408 / 407 / 408 ms |
| clearing slices (whole run) | 148 / 145 / 147 ms | 195 / 185 / 179 ms |
| termination pauses (whole run) | 23.5 / 23.3 / 21.9 ms | 21.5 / 22.1 / 22.3 ms |
| full cycles per window / wall start->sweep end | 27/26/26, 113/111/110 ms | 30/30/29, 53/55/55 ms |
| GC heap resident mean (load phase) | 72.3 / 70.5 / 72.9 MB | 61.7 / 62.2 / 60.3 MB |
| peak RSS | 272 / 248 / 255 MB | 239 / 238 / 236 MB |
| young pause p50 / p99 | 0.227 / 0.823 ms | 0.227 / 0.80 ms |
| all pauses (cpu) p99 / p999 | 0.81 / 0.93 ms | 0.83 / 1.31-1.39 ms |
| marker thread | - | ~1030 ms per run, 5.1-5.3 M objects, 230-263 k fences |

(Lane load 42-66 during these rounds: other workers' campaigns.)

bench.py on the lane, 5 runs, landed tree binary (tree1), switch off / on, s and peak MB
(CRuby+YJIT in brackets): binary_trees 0.407/88 -> 0.505/79 (0.577/27),
array_ops 0.377/107 -> 0.374/75 (0.857/84), hash_ops 0.793/80 -> 0.790/83 (1.302/87),
string_build 0.245/77 -> 0.267/79 (0.275/64), alloc 0.122/14 -> 0.123/14. Earlier
binary c13: binary_trees 0.393 -> 0.548 s. Off the lane binary_trees is 0.87 vs 0.90 s:
the slowdown is the marker sharing the lane's 4 cores with the mutator.

Task 2 (keep short-lived garbage out of old space), measured: promotion age
`JDRUBY_GC_AGE=2` (promoted at the 3rd young survival; header bits 24..25 are
now GC-owned, `GC_AGE_MASK`) with the concurrent cycle, landed tree, lane, 3
interleaved rounds against age 1: promoted objects 2.58/2.21/2.52 M vs
3.57/3.86/3.61 M (-30%), full cycles per window 22/19/23 vs 28/29/28, young p50
0.175 vs 0.227 ms, but GC heap resident 62.6/59.5/60.7 vs 60.1/63.6/59.7 MB (same)
and GC time 1613/1577/1593 vs 1544/1573/1521 ms (+3%): the same verdict as rt21's
promotion-collection experiment; default stays 1. Same rounds, switch off:
req/s 45.4/45.6/45.5 (on: 45.0/45.2/45.0), GC time 1668/1660/1680 ms, resident
75.0/71.0/74.3 MB, peak RSS 267/252/266 MB (on: 249/246/234). Young p99 was
~1.07 ms in all three variants on this tree (0.80-0.82 in the c13 rounds; lane
load 42-54). Not done: young buffers (Task 2b: String/Hash/Array buffers under
8 KB are already ordinary nursery objects, born old only through `adopt_buffer`
of an old owner), nursery sizing (2c: young limit sits at its 8 MB maximum on
Rails), earlier full cycles (2d, below).

Old factor with
the concurrent cycle (c12, 3 rounds): 120 = GC heap resident 50.8 MB, peak RSS
215-223 MB, GC time 1591-1629 ms (+15%), req/s 43.5-44.9; 100 = thrashing
(177 major cycles in one run, GC time 2527 ms; two of its three runs lost the
server: c12 still had the buffer-slice bug fixed in c13, so these runs need
repeating on the landed tree). Default stays 150.

Found and fixed on the way (each reproduced by tests/lang/16_gc_stress/alloc_churn.rb
under `JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_GC_CONC_STRESS=1`, tiers 0-2,
and by `tools/crash_campaign.sh app_flow 80 12`: c12 3 SIGSEGV of 80 in
`class::mtable_epoch` from Hash key lookups, c13 0 of 80): markers tracing
uninitialised objects (fresh-object rule), REM/CREM bits left by barriers racing
the clearing, buffer slots read without a fence and fresh buffers left unmarked
(the app_flow crash). Still OFF and open: clearing by the markers
(`JDRUBY_GC_CONC_CLEAR=1`: 2 of 24 alloc_churn runs lose header marks) and big
deltas handed to the markers (`JDRUBY_GC_CONC_DELTA=1`: 0 of 24 since the buffer
fix, not measured).

## Round 12 (gcx2): measured against CRuby/YJIT; the allocate/reclaim path (ADR 0007)

Scripts: `gcx2_base.sh` (stats + perf + CRuby/YJIT GC.stat windows),
`gcx2_ab.sh` (interleaved env-variant A/B on one binary; one line per run).

**Baseline (lane, one run each).** GC.stat over the 20 s load window:
JDRuby 58.4 req/s, collector time 510 ms (0.44 ms/request; about 0.8 with
the mutator-side lazy sweep), 102 collections, 29.3k objects/request;
CRuby 43.4 req/s, 1032 ms (1.19 ms/request), 133 collections, 19.2k;
CRuby+YJIT 63.6 req/s, 2538 ms (2.0 ms/request), 250 collections, 25.8k.
perf self: `jdruby_gc` 8.25% of CPU (marking about 1.9%; `sweep_one` 2.33,
`alloc_slow` 1.67, `prepare_hole` 0.77, `close_tlab` 0.71), mimalloc 5.6%.
`sweep_one` annotate: 34% `finalize()` header reads of dead finalizable
objects (3.3-3.7M finalized per run = about 1450 per request: every typed
kind has a `Box<dyn Payload>` and a finalizer), 18% survivor header reads
for aging. `alloc_slow` annotate: 75% heap mutex unlock (3.4M locked slow
paths per run).

**A/B on the Rails server (3 interleaved rounds unless noted; req/s is
inside the lane noise of +-2% for every variant, so the phase times are the
result):**

| variant | lazy_sweep ms per run | locked slow paths | req/s |
|---|---|---|---|
| all off (`DENSE_LINES=0 YSWEEP=0`) | 1154 / 1214 / 1192 | (not counted) | 58.2 / 58.8 / 51.3 |
| dense blocks only | 1026 / 1072 / 981 | | 59.2 / 58.0 / 56.8 |
| young-line sweep only | 1199 / 1191 / 1199 | | 57.0 / 57.2 / 56.3 |
| both | 1088 / 1127 / 1035 | 3.3-3.4M | 58.0 / 57.6 / 57.7 |
| both, `DENSE_LINES=120` | 1104 / 1099 / 967 | | 58.1 / 58.4 / 56.6 |
| + `JDRUBY_GC_THREADS=0` | 1100 / 1116 / 1054 | 3.3-3.6M | 58.8 / 57.2 / 57.0 |
| + `JDRUBY_GC_LOCAL_HOLES=1` | 1142 / 1119 / 1116 | 0.24-0.25M | 57.6 / 58.4 / 57.1 |
| + both of those | 1084 / 1088 / 1089 | 0.25M | 58.0 / 58.6 / 56.8 |
| + un-aging list (2 rounds; old / unage off / on) | 1132, 1126 / 1018, 1027 / 978 | | 57.7, 57.6 / 57.2, 57.8 / 58.2 |

Reading: the young-line sweep alone changed nothing (the sweep's time was
header reads, not the walk over old objects); dense blocks -10%; the
un-aging list another -5%: 1130 -> 980 ms per run (-13%, about 0.35% of
CPU). Removing the sweeper thread or 93% of the heap-lock acquisitions
does not show in req/s. None of the allocator-path changes moves the
scoreboard: what is left of the sweep is the finalizer pass and the
metadata of about 250k block sweeps per run.

**Landed (default on, kill switches):** `JDRUBY_GC_DENSE_LINES` (64; 0 off),
`JDRUBY_GC_YSWEEP` (1; 0 off; 2 = check against a full recompute),
`JDRUBY_GC_UNAGE` (1; 0 off), `jdruby_gc::try_extend` (`JDRUBY_GC_EXTEND=0`
off; not called by the runtime yet), prefetch of dead finalizable objects
in the sweep. New census fields on the `JDGC stacks` line: `slow_locked`,
`dense_acq`, `ysweep_fast`, `ysweep_full`, `ysweep_redo`. Unit test
`try_extend_newest_object_in_place`.

**What would move it (not in this crate):** typed payloads inline in the
GC object without a finalizer (removes the finalizer pass, lets a wholly
dead young block be reclaimed without reading its bitmaps, lets helper
threads sweep everything, removes about 1450 mallocs + frees per request).

## Round 13 (gcx3): aging cap, free-block retention, promotion age 2, pause anatomy

Rails server, quiet lane, same binary per table (20 s windows).

**Landed (default on, kill switches):** aging cap follows the young space
(`JDRUBY_GC_AGING_SCALE=0` off); free blocks retained by measured
free-list demand (`JDRUBY_GC_RETAIN_DEMAND=0` off); runtime default
promotion age 2 (`JDRUBY_GC_AGE=1` = old; set in jdruby-runtime vm.rs, the
crate's `Config::DEFAULT` stays 1 because the unit tests assume promotion
at the second survival); lock-free `total_allocated_objects()` /
`total_pause_ns()` for `GC.stat(:total_allocated_objects)` and
`GC.total_time`; prefetch in the aging loop of the last young pause.

| binary b10, 3 interleaved rounds | req/s | GC ms per window | peak RSS MB |
|---|---|---|---|
| default (age 2) | 60.0, 58.7 (r1 lost) | 476, 501 | 246, 254 |
| `JDRUBY_GC_AGE=1` | 59.0, 58.0, 59.2 | 584, 490, 568 | 264, 276, 275 |
| + `AGING_SCALE=0 RETAIN_DEMAND=0` (before this round) | 58.5, 59.6, 59.0 | 778, 638, 693 | 281, 282, 277 |

Other variants (b8, 2 rounds): age 3 = age 2 within noise (507/491 ms,
247/252 MB); `JDRUBY_GC_YOUNG_SCALE_KB=16384` doubles GC time (1032/1063
ms) for no RSS gain (256/257 MB): rejected. bench.py 5 runs, default vs age
2 (s / peak MB): binary_trees 0.410/97 -> 0.388/89, array_ops 0.374/113 =,
hash_ops 0.795/86 =, string_build 0.240/77 -> 0.237/81.

Age 2 gate (frozen b8 with `JDRUBY_GC_AGE=2`): conform 254 x3 tiers +
stress/verify t1/t2, stdlib 161/161, Rails app x3 fails 0, mailer 0 bad of
3000, rails-new 0 bad of 100 with `JDRUBY_HASH_CHECK` +
`JDRUBY_GC_CHECK_LARGE` (the check rt18's age-2 attempt failed), app_flow 0
crashes.

**Pause anatomy** (`bench/gc/gcx3_trace.sh`, every young pause traced, off
the lane): per young collection, the last pause is 1.4-2.0 ms = suspended
stack ranges + thread stack 0.6-0.7, one header write per aging survivor
(~20k) 0.4-0.5, weak callbacks 0.3 (seven runtime tables walked in full by
every young collection: the tables' owners should keep a young-entries
flag); plus ~1.9 root-scan pauses of 0.7-0.9 ms (first pause and failed
termination attempts, each rescans the 26k-word thread stack). p99 stays
1.3-1.4 ms in every variant above.

**Negative result (in tree, default off):** `JDRUBY_GC_STACK_DELTA=1` /
`JDRUBY_GC_RANGE_DELTA=1` remember the previous conservative scan of a
stack and look up only changed words. A plain stack word costs ~4 ns
(deep-recursion micro `bench/gc/gcx3_deep.rb`) to ~15 ns (Rails), the
compare ~5 ns: Rails stack phase -5..10%, the micro +27%.

**Not done:** pauses <= 100 us (needs precise frame liveness or a stack
watermark so termination attempts do not rescan the whole stack),
concurrent marking default on, GC heap <= 40 MB (floor with a ~25 MB
nursery is about 50-55 MB).

## Round 14 (gcx4): collections chased by multi-MB buffers never ended

**Cause of the large-buffer peaks** (yj10: `bench/micro/array_sparse.rb`
249 MB vs CRuby/YJIT 91; same family `array_ops` 113 vs 85). Large
allocations DO count toward the young trigger. What failed is ending the
collection: large bytes count 1/8 in `runaway_bytes`, a slice runs only on
an allocation slow path, and a program that allocates 4-8 MB pointer
buffers enters it once per buffer. Each ~300 us slice scanned less than the
next buffer added (a fresh buffer on the stack is scanned in full by the
termination attempt), so the young collection (and, once the first survivors
were promoted, the full cycle) never finished: `array_sparse` allocated
229 MB with `young=0 full=0 freed=0`. `JDRUBY_GC_STATS=1` shows it at once.

**Fix (collect.rs, default ON):**
* Young slices and full-cycle slices that follow >= 2 MB of large buffers
  allocated *during* the collection get marking time in proportion:
  `JDRUBY_GC_YASSIST_US_PER_MB` (1000), cap `JDRUBY_GC_YASSIST_CAP_US`
  (8000), threshold `JDRUBY_GC_YASSIST_MIN_KB` (2048), kill
  `JDRUBY_GC_YASSIST=0`. A slice ends when marking is done, so pointer-free
  buffers (String bytes) cost nothing. The allocation of such a buffer
  costs the mutator more than the assist (page faults).
* `Visitor::scan_range` skips a 1024-word chunk without heap words by one
  branch-free pass (`JDRUBY_GC_RANGE_FAST=0` = off).
* Unit tests: `large_buffer_churn_is_collected` (fails with
  `JDRUBY_GC_YASSIST=0`: 1 collection completed) and `promotion_age_two`
  (the runtime default age; the crate default stays 1).

**Lane, b6 (best of 5; `jd-off` = `YASSIST=0 RANGE_FAST=0`, same binary):**

| benchmark | jd | jd-off | YJIT |
|---|---|---|---|
| array_sparse | 0.250 s / 108 MB | 0.220 s / 250 MB | 0.210 s / 91 MB |
| array_ops | 0.380 s / 69 MB | 0.380 s / 89 MB | 0.870 s / 84 MB |
| string_build | 0.240 s / 76 MB | 0.240 s / 76 MB | 0.270 s / 64 MB |
| hash_ops | 0.820 s / 94 MB | 0.820 s / 92 MB | 1.360 s / 86 MB |
| binary_trees | 0.410 s / 99 MB | 0.410 s / 101 MB | 0.590 s / 26 MB |

`array_sparse` pays 0.03 s for it: its marking is ~28M nil words scanned
several times (11% of its CPU in `scan_range` before the pre-pass). A
`NOREF` Array strategy (immediates only: asked of yj11, chat 25978) would
make that free. `string_build` and `binary_trees` are not this problem
(`binary_trees`: dead values in stale interpreter registers; `string_build`:
not investigated).

Rails server, b6, 3 interleaved rounds, default vs off: req/s 62.7/61.6/61.4
vs 61.0/61.0/62.0; GC time per 20 s window 500/518/498 vs 513/523/507 ms;
pause p99 1.36/1.31/1.32 vs 1.36/1.41/1.34 ms; peak RSS 257/241/236 vs
246/251/244 MB: neutral, as intended.

Final binary b9 (md5 2fd18cd3, tree of 23:35 with the other lanes' changes;
same script `bench/gc/gcx4_lane3.sh`): array_sparse 0.250 s / 109 MB vs off
0.200 s / 250 MB (YJIT 0.210 / 91); array_ops 0.350 s / 85 MB vs off
0.360 s / 111 MB (YJIT 0.860 / 84); string_build 0.240 s / 76 MB both;
hash_ops 0.820 s / 90 vs 88 MB; binary_trees 0.410 s / 105 vs 109 MB.
Rails, 3 rounds, default vs off: req/s 62.2/62.8/62.0 vs 62.2/63.0/62.2;
GC time 426/496/552 vs 512/513/515 ms; p99 1.31/1.35/1.34 vs 1.35/1.33/1.36
ms; p999 1.72/1.69/2.12 vs 1.63/1.58/1.68 ms; peak 261/244/257 vs
245/257/246 MB. Neutral within the noise of three rounds; the p999 of
round 3 (2.12 ms) is one sample and was not repeated.

Gate b9 (`gcx3_gate.sh long`): conform 260/260 x3 tiers plain and tiers 1/2
STRESS+VERIFY, stdlib 172/172, gem_rails_app x3 fails 0, mailer 0 bad of
3000, rails-new 0 bad of 100 with HASH_CHECK + CHECK_LARGE, gc unit tests
42 runs of 44 passed. The gate's own app_flow step stopped after 20 runs
when the box disk filled for three minutes (23:47-23:50, "No space left on
device", not this lane's files); rerun alone: 0 bad of 80.

**A wrong first version is a data point for the pause work.** It counted
large bytes since the *previous* collection, so on Rails every collection's
second slice got up to 8 ms. Lane (b4/b5, same binary): GC time per window
541 -> 322-363 ms, stack phase 328 -> 223-243 ms, peak RSS -12..17 MB at
equal req/s; pause p99 1.33 -> 2.6-2.8 ms, p999 1.8 -> 4.4-5.3 ms. Fewer,
longer slices cut total GC time by a third because each failed termination
attempt rescans the whole stack. Rejected as default (pauses), but it bounds
what a stack watermark can win: about a third of GC time.

**Negative result (in tree, default off, `JDRUBY_GC_CCACHE=1`):** a
per-collection direct-mapped cache of conservative words that already hit
an object (skips index lookup, pin and mark on rescans). Rails lane, 2
rounds: stack phase 325/311 ms vs 328/321, p99 1.29-1.38 vs 1.35-1.46 ms.
The lookup of repeated hits is not where the stack scan's time goes.

**Not done:** pauses <= 100 us (needs precise stack maps for interpreter,
baseline and LLVM frames plus a return barrier, or a watermark that
survives writes into frame-resident Envs: blocks write captured variables
of outer frames through env pointers, so "a frame below the top is
unchanged" does not hold today); weak callbacks in young collections (seven
runtime tables walked in full: their owners need a young-entries flag);
concurrent marking default on; old-space evacuation with concurrent
marking; footprint 1.5x live.

## Round 15 (gcx5): the terminating young pause, lazy unaging, weak tables, chunk cache

Goal of the round: pauses (p99 <= 100 us, p999 <= 500 us on the Rails
server) and footprint. Result (final binary b14): p99 1.25 -> 0.72 ms and
p999 1.73 -> 0.95 ms with GC time and throughput unchanged, and 20 MB less
peak RSS from the large-object mapping threshold; the targets are **not** met, and the
footprint did not move.

Anatomy before (gcx3_trace.sh on the lane, one line per pause): the
terminating pause of a young collection took 1.41 ms: suspended stacks
0.37 ms (10 parked thread/coroutine ranges, 24k words, all scanned there),
the running stack 0.22 ms, one header write per aging survivor 0.34 ms
(20k), weak callbacks 0.26 ms, rest 0.2 ms. The other root-scan pauses
(first pause and failed termination attempts, 1.9 per collection) took
0.61 ms, 0.45 ms of it the running stack (26k words).

What landed (all default ON, `=0` turns each off):

| switch | what |
|---|---|
| `JDRUBY_GC_RANGE_PRESCAN` | each marking slice scans one parked range this collection has not scanned in its current registration and records its words (`scan_words_delta`); the terminating pause compares and looks up only what changed |
| `JDRUBY_GC_UNAGE_LAZY` | the terminating pause hands the aging list to `Heap::aged_pending`; headers lose `GC_MARK \| GC_AGING` 1024 per allocation slow path (`unage_headers`), forced before any pause and before the bitmap pass |
| `JDRUBY_GC_WEAK_YOUNG` | `jdruby_gc::WeakTable` (skip a weak table with no young entry: subclass lists, finalizer table, WeakMaps) and young-entry lists (global method cache, exivar table) |
| `JDRUBY_GC_CHUNK_CACHE` | conservative words in young collections: the block chunk of a 1 MiB granule is cached for the pause (the general path did three page-set probes and two binary searches per candidate word) |

Also new: `JDRUBY_GC_MEMLIMIT=<n>[k|m|g]` (default unset), a soft limit on
process RSS: caps the next young space at what the limit leaves, returns
free blocks early and starts a full cycle sooner when within 10% of it.

Rails server, quiet lane, same binary (b12, 8202dc76: prescan still in its
unsound first version, see below), 3 interleaved rounds
(`bench/gc/gcx5_lane.sh`); `off` = the four switches at 0, `nolazy` =
`JDRUBY_GC_UNAGE_LAZY=0` only:

| | req/s | GC time ms / 20 s | pause p99 ms | pause p999 ms | peak RSS MB |
|---|---|---|---|---|---|
| default | 63.4 / 65.6 / 65.2 | 403 / 485 / 428 | 0.666 / 0.662 / 0.644 | 0.854 / 0.931 / 0.907 | 240 / 249 / 240 |
| nolazy | 64.4 / 65.4 / 65.3 | 480 / 421 / 479 | 0.857 / 0.822 / 0.902 | 1.274 / 1.136 / 1.231 | 250 / 241 / 249 |
| off | 64.0 / 65.0 / 65.2 | 517 / 519 / 473 | 1.310 / 1.213 / 1.341 | 1.821 / 2.008 / 1.769 | 254 / 262 / 238 |
| `JDRUBY_GC_MEMLIMIT=190` | 55.6 / 55.2 / 53.9 | 2905 / 2912 / 2848 | 0.754 / 0.780 / 0.784 | 0.897 / 0.955 / 0.978 | 221 / 221 / 219 |

The memory limit of 190 MB is below what the process holds outside the
young space, so the young space sat at its 1 MiB floor (1000 young
collections per window instead of 110): 25-30 MB less RSS for 15% of the
throughput. It is a knob for memory-bound deployments, not a default.

Chunk cache alone (gcx3_trace.sh off the lane, load 50-68, words_ms per
terminating pause for 23k stack words): 0.228 / 0.216 / 0.234 ms with it,
0.330 ms without.

**Lazy unaging: two wrong versions before the right one.** Until its header
pass a survivor carries `GC_MARK | GC_AGING` with no collection running, so
a store of a young value into it is remembered by the barrier (12-20
survivors per collection on Rails).
1. Promote such a survivor (a young object must not sit in a remembered
   set): request-scoped holders became old, kept their young subtrees
   alive until those were promoted too (21.5k vs 11.8k objects marked per
   collection off the lane). Lane: promoted objects per run 1.13M
   vs 164k, 18 full cycles vs 2, mark phase 705 vs 265 ms, peak 262-276 vs
   244 MB (binaries b1 and b4; found by the lane A/B, not by the gate).
2. Keep it young, keep `GC_REM` and the entry, and mark it when the next
   young collection meets the entry: the verifier rejects `GC_REM` without a
   mark bitmap bit (stress+verify conform 1 of 273; this state was in the
   shared tree for about an hour), and as a root for one collection each
   dead holder kept what it held: lane (b8) mark phase 417 / 437 vs 245 / 250 ms,
   young slices per run 6351 vs 3509, peak 262 / 250 vs 236 / 244 MB.
3. Landed: the header pass clears `GC_REM` too and the young collector
   drops a remembered-set entry that names a white young object
   (`rescan_entry_inner`): if the collection reaches the object it is traced
   in full, and stores into it once it is black are remembered again.
   Objects marked per collection 12.9k vs 12.8k (lazy vs not).
Unit test `survivor_remembered_before_lazy_unage`.

A fourth lesson from the same A/B: `finish_cost_ns` (the estimate of the
end-of-collection header writes) is taken off every slice's budget. With
the writes gone it was set to ~0, slices ran their full budget (median
0.28 instead of 0.11 ms) and marking was not paced any more. The estimate
is kept as it was.

**Negative results.** A prefetch ring in `scan_words` (prefetch the young
flag, start-bitmap word and header of a candidate 8 candidates ahead):
0.32 vs 0.28 ms words_ms per pause, removed. The conservative-word cache
of round 14 (`JDRUBY_GC_CCACHE`, default off, no gain) is removed: the
chunk cache covers the lookup cost it aimed at.

**The first prescan was unsound (found by the gate's VERIFY soak of b12).**
It scanned a parked range in a slice and then skipped it in the
terminating pause, on the assumption that a parked stack does not change.
It does: code running elsewhere writes captured variables of a parked
frame through env pointers. The verifier caught a fresh Hash (`"href" =>
"/posts/184"`) reachable only from a parked coroutine stack and unmarked at
the end of a young collection, about two minutes into the soak; the soak
of b1 with the same code had passed, so the gate's other steps and one
soak are not enough to catch this class. Every binary from b1 to b13 (and
the commit made from the tree in between) has it;
`JDRUBY_GC_RANGE_PRESCAN=0` avoids it. Fixed in b14: the prescan goes
through `scan_words_delta`, which records each word and what it hit, and
the terminating pause compares the range with that record and looks up
the words that changed or hit nothing then (40 us instead of 370 for 24k
words when nothing changed). The same assumption predates this round in
two places that were not changed: `young_scan_skip` for threads BLOCKING
since their last scan, and the `RANGE_CACHE` replay for ranges not resumed
since the previous collection.

**Final binary b14 (6ae63598)**: sound prescan, and large objects mapped
directly from 84 KiB instead of 256 KiB (`JDRUBY_GC_LARGE_MAP_KB`, cg31's
finding: 84-256 KiB objects going through mimalloc stayed resident after
being freed). Lane, 3 interleaved rounds; `off` = the four switches at 0,
`map256` = `JDRUBY_GC_LARGE_MAP_KB=256`:

| | req/s | GC time ms / 20 s | pause p99 ms | pause p999 ms | peak RSS MB |
|---|---|---|---|---|---|
| default | 68.2 / 67.8 / 67.2 | 482 / 478 / 502 | 0.757 / 0.719 / 0.692 | 1.040 / 0.968 / 0.849 | 229 / 232 / 237 |
| off | 67.0 / 66.7 / 68.4 | 504 / 477 / 501 | 1.224 / 1.267 / 1.246 | 1.924 / 1.575 / 1.695 | 232 / 234 / 231 |
| map256 | 67.8 / 66.1 / 62.8 | 493 / 443 / 527 | 0.736 / 0.732 / 0.772 | 0.883 / 1.048 / 1.014 | 250 / 252 / 260 |

The sound prescan costs about 0.06 ms of p99 against b12 (stack phase
322-365 vs 280-296 ms per run: the parked ranges are now read twice).

**Concurrent old marking stays default OFF, without a finding against
it.** 10-minute soak with `JDRUBY_GC_CONCURRENT=1` under `JDRUBY_GC_VERIFY=1`
(every 20th young collection, off the lane): no verifier report, no bad
response, 408 full cycles, termination pauses p50 42 ms, 20.8 req/s. The
same soak without it: 487 (b1) and 350 (b14) full cycles, termination
pauses p50 43 ms, 16.8 and 22.2 req/s: the soak's app grows (every request
renders all posts) and the verifier runs inside those pauses, so these
numbers say nothing about concurrency. Lane without the verifier (b12, 2
rounds, concurrent vs not): req/s 66.1 / 65.6 vs 63.6 / 65.0, p99 0.625 /
0.650 vs 0.684 / 0.671 ms, p999 1.033 / 1.000 vs 0.982 / 0.920 ms, peak
234 / 241 vs 245 / 244 MB. Not made the default because young collections
during a concurrent cycle, `CONC_CLEAR` and `CONC_DELTA` were not looked at
this round and the soak was run once.

**Memory, measured but not changed.** Rails GC heap 62-66 MB resident at
20-22 MB live (3x): blocks 53 MB of which used lines 19-22 MB, the rest is
the young space (limit = live size, 21 MB) allocated into the holes of
1500-1700 partial blocks, plus 7-9 MB large objects. Evacuating sparse old
blocks would turn hole space into whole free blocks without changing what
is resident; the lever is the young space size, which the CPU-share
controller holds at its maximum on Rails. binary_trees (83-102 MB vs YJIT
26): the first full cycle (t = 54 ms) still finds the 10.5 MB stretch tree
through a stale interpreter register, so live = 18.3 MB, the heap goal is
73 MB and the old-factor trigger 27 MB; 24 MB of free blocks stay resident
at exit (demand-based retention). Needs precise register liveness (cpx2).
string_build (77 vs 64 MB): 47.6 MB live at the end, of which 19.5 MB in 4
large buffers; rust_commit 72 MB; not investigated further. array_sparse:
14 MB / 0.06 s after ax1's sparse arrays (YJIT 91 MB / 0.21 s).

Micro peaks on the lane (best of 5, b12): array_ops 0.30 s / 82 MB (YJIT
0.83 / 84), string_build 0.22 / 77 (0.27 / 64), hash_ops 0.76 / 93
(1.30 / 87), binary_trees 0.41 / 102 (0.58 / 26).

**Not done:** p99 <= 100 us / p999 <= 500 us. What is left of a root-scan
pause is the running stack: 0.25-0.45 ms for 23-27k words, 1.9 such pauses
per collection plus the terminating one. No frame record or stack-skip
callback was wired (nothing registers `set_stack_skip_fn`), no watermark or
return barrier. The largest weak callback (the second registered, 80 us
per young collection) did not shrink with the young-entry lists; which
table it is and why was not established. Footprint targets; evacuation
with concurrent marking; `JDRUBY_GC_MEMLIMIT` has no unit test.
`JDRUBY_GC_UNAGE_NOW` (whole header pass right after the pause) is an
experiment switch left in.

## Parked roots and barrier failures (2026-12-17)

A suspended fiber's stack and a blocked thread's saved roots can change
through another context. A registration or blocking sequence number alone
cannot authorize skipping a scan. Young collections now compare actual
words before reusing lookup results and revisit the thread roots at each
termination attempt. The two `parked_` regressions exercise writes without
resumption, both between collections and between slices. They also pass
with `JDRUBY_GC_RANGE_PRESCAN=0`.

If a marker cannot establish a process-wide barrier, markers stop taking
work and paused slices finish the queue. A subprocess test forces the
failure with two markers. `memlimit_parsing_and_nursery_budget` covers
overflow, units and the 90% pressure threshold. The limit remains soft.

On the [Rails comparison](../../docs/adr/0008-request-cpu-outside-the-collector.md#rails-server-build-2026-12-17)
workload, a separate three-round run with `JDRUBY_GC_STATS=1` measured
all pauses over the server lifetime, including boot and warm-up.

| Build | p50 per run, ms | p99 per run, ms | Longest pause, ms |
|---|---|---|---:|
| Previous release | 0.092 / 0.080 / 0.087 | 0.725 / 0.706 / 0.701 | 8.205 |
| Server PGO | 0.068 / 0.065 / 0.066 | 0.738 / 0.699 / 0.696 | 9.844 |

The median pause fell, p99 was similar, and the largest pause grew. The
new build accumulated more total pause time (1.09–1.19 s vs 0.90–0.99 s).
The fixed-duration workload creates more posts at higher throughput.
These runs compare whole builds and cannot isolate the collector's cost.
With concurrent marking and verification enabled together, 770 warm-up
and 3,405 measured requests completed with no bad status or verifier report.
Verification re-marks the heap and is excluded from latency measurements.

On `LIVE_MB=500 ITERS=4000` with `bench/gc/latency.rb`, one run per build
gave p99 0.346 ms before and 0.333 ms with server PGO. Both matched CRuby
on the heap walk (15937484) and checksum (12211488).
