# GC latency benchmarks

* `latency.rb` — builds `LIVE_MB` of long-lived data (linked nodes, arrays of
  arrays, small hashes, ~60-byte strings; one unit is ~640 bytes live in JDGC),
  then runs `ITERS` iterations that allocate short-lived garbage, replace
  medium-lived objects in a 4096-slot ring and store young objects into random
  old ones (write-barrier traffic). Every iteration and every 64-unit build
  chunk is timed, so a pause shows up as a long iteration in any
  implementation. Prints p50/p99/p999/max iteration time, the longest build
  chunk, and a checksum (must match CRuby).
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
Knobs: `JDRUBY_GC_SLICE_US` (slice budget, default 300), `JDRUBY_GC_SLICE_KB`
(allocation between slices, default 256), `JDRUBY_GC_VERIFY=1`,
`JDRUBY_GC_OLD_GROWTH`, `JDRUBY_GC_HEAP_MB`, `JDRUBY_GC_YOUNG_MB`.

No Go toolchain is installed on the box, so there is no Go comparison.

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
