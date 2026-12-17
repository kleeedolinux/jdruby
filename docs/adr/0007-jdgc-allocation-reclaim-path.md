# ADR 0007: JDGC after measurement against CRuby and Go: the allocate/reclaim path

Status: partly implemented by gcx2 (2026-12-16). Each mechanism below says
whether it is in the tree, its switch and its measured effect. The numbers
are from the quiet lane on the Rails 8.1 scoreboard app (20 s warm-up + 20 s
load) unless noted.

## Context: what the measurements say

One run each, same load, tree of 2026-12-16 17:10 box time (GC.stat window
of the 20 s load):

| | req/s | collector time | per request | collections | objects/request |
|---|---|---|---|---|---|
| JDRuby | 58.4 | 510 ms | 0.44 ms (about 0.8 ms with the mutator-side lazy sweep) | 102 | 29.3k |
| CRuby 4.0.9 | 43.4 | 1032 ms | 1.19 ms | 133 | 19.2k |
| CRuby + YJIT | 63.6 | 2538 ms | 2.0 ms (12.7% of wall) | 250 | 25.8k |

So JDGC already spends 2.5-4x less collector time per request than CRuby's
collector, with or without YJIT. The collector is **not** where the
remaining throughput gap to YJIT is. perf (self time, same run):
`jdruby_gc` 8.25% of CPU, of which marking (`visit_*`) is about 1.9%. The
rest is the allocate/reclaim path: `sweep_one` 2.33, `alloc_slow` 1.67,
`prepare_hole` 0.77, `close_tlab` 0.71, `next_hole` 0.37. Outside the crate
but caused by object design: mimalloc 5.6% (`_mi_page_malloc_zero` 3.27),
`memmove` 2.3%.

perf annotate of `sweep_one`:

* 34% is `finalize()` reading the header of every **dead finalizable
  object** (a cache miss each). 3.34M objects are finalized per run, about
  1450 per request: every "typed" kind (MatchData, Time, Struct, Data,
  Method, Enumerator, Binding, Regexp, Set, ...; runtime obj.rs
  `install_gc_hooks`, `fin_typed`) keeps its payload in a mimalloc
  `Box<dyn Payload>` and needs a finalizer to drop it. That is one malloc,
  one free and one cold header read per object, and blocks holding them
  cannot be swept by helper threads (finalizers run runtime code):
  `bg_swept` 5k blocks against about 250k swept by the mutator.
* 18% is reading **survivor headers** to find aged objects (the sweep
  rediscovers what `young_finish` already had in a list).

perf annotate of `alloc_slow`: 75% is the heap mutex unlock. 3.4M locked
slow paths per run (one per hole), on a lock that the sweeper thread also
takes.

Heap shape: 28 MB live in about 2100 partial blocks (104 MB heap); young
objects were bump-allocated into the holes of every partial block.

## What CRuby and Go do, and what applies here

CRuby 4.0 (gc/default/default.c): size pools with fixed slot sizes and
free lists per page, mark and "uncollectible"/remembered bitmaps per page,
generational by object age 0..3 with a remembered set and WB-unprotected
objects, incremental marking only for major collections, minor collections
fully stop-the-world, lazy sweep page by page, triggers on slot count and
malloc increase. Taken: nothing structural. Its minor pauses are
milliseconds and its allocation is a free-list pop; JDGC's bump allocation
and bounded pauses are ahead. The useful idea is **embedding**: variable
width objects (payload in the slot) so that most Strings, Arrays, Hashes,
MatchData and Structs are one allocation with no finalizer. That is the
answer to the typed-payload cost above and belongs to the object layouts
(runtime/core), with `try_extend` below as the heap's part.

Go (runtime/mgc.go, mgcpacer.go, mgcsweep.go, mheap/mcentral/mcache):
non-generational concurrent mark and sweep, size-classed spans with
per-P caches (no lock on the allocation path), **sweeping that is a bitmap
swap** (the mark bits become the allocation bits; no per-object work, no
finalizer scan: finalizers are a separate, rare special record), a pacer
driven by a heap goal with mutator assists, a scavenger that returns
memory. Taken: (1) reclamation must not touch objects: sweeping is bitmap
arithmetic, and finalizable objects must be rare records, not 5% of all
allocations; (2) the allocation slow path must not take a global lock;
(3) pacing by heap goal exists already (old factor, live-size nursery).
Rejected: giving up the generational nursery. Rails allocates 130 MB/s of
which more than 95% dies young; Go's design would mark the whole heap every
few hundred MB (that is what CRuby+YJIT's 250 collections per window look
like). Pauses of tens of microseconds like Go's need stack scanning that is
incremental or precise (stack maps); JDGC scans about 33k stack words per
scan conservatively (0.3 s per run in total), so its floor is a few hundred
microseconds until frames publish liveness (`set_stack_skip_fn` exists; no
tier registers through it yet).

Immix/LXR: line-granular reclamation, as here. The copying nursery of
sticky Immix / LXR would remove the young sweep and fragmentation
altogether; with conservative stacks it has to be mostly-copying (pin what
the stack names). The machinery exists (rt9: slot visitors, pinning,
forwarding) but copying requires single-pause young collections and a
soak of every raw-pointer holder. Not started; see "Next".

## Decisions

1. **Sparse/dense blocks** (in tree, `JDRUBY_GC_DENSE_LINES`, default 64,
   0 = off). A partial block with fewer free lines than that is `LS_DENSE`
   (heap.rs `Heap::dense`): young allocation uses sparse and free blocks and
   takes dense ones only before the heap would grow. Effect: lazy sweep
   about -10% (1154/1214/1192 -> 1026/1072/981 ms per run), req/s within
   noise.
2. **Young sweep that touches only young lines** (in tree,
   `JDRUBY_GC_YSWEEP`, 1 = on, 0 = off, 2 = check every block against a
   full recompute and abort on a difference). collect.rs
   `sweep_block_young`: line marks of the previous sweep are kept; new
   survivors (start & mark in a line that was unmarked) get their lines;
   dead objects lose their start bit word-wise; lines of dead aged
   survivors are recomputed locally. Measured alone it did not reduce the
   lazy sweep: the time was in header reads, not in walking old objects
   (the hypothesis was wrong); it is the base for 3.
3. **Aged survivors un-aged from a list** (in tree, `JDRUBY_GC_UNAGE`,
   default on, 0 = the header-reading sweep). `young_finish` already clears
   `GC_MARK` in the header of each aged survivor; their mark bitmap bit
   stays so the sweep sees them as live, and `unage_pending` clears those
   bits when every block is swept (mutator thread, heap lock, before any
   collection starts). The sweep no longer reads survivor headers after
   young collections.
4. **In-place growth of the newest object** (in tree, `jdruby_gc::try_extend`,
   `JDRUBY_GC_EXTEND=0` off): the last object of the thread's bump hole
   grows without a copy. For buffer-backed containers (Array, String, Hash
   entry and index buffers) and, once objects embed their storage, for the
   owner itself. The runtime call sites (buf.rs `grow_exact`, hash.rs
   `regrow` and index growth) belong to the layout owner (yj8); patch
   posted in chat 25493.

7. **A collection chased by large buffers gets marking time in proportion
   (gcx4, 2026-12-16).** A slice runs only on an allocation slow path. A
   program that allocates multi-MB pointer buffers enters it once per
   buffer, and each ~300 us slice marked less than the next buffer added,
   so the collection never ended (`array_sparse`: 229 MB allocated, zero
   collections completed, peak 250 MB). Young slices and full-cycle slices
   that follow >= 2 MB of large buffers allocated during the running
   collection now get 1 ms per MB, capped at 8 ms (`JDRUBY_GC_YASSIST=0`
   off; `JDRUBY_GC_YASSIST_US_PER_MB`, `_CAP_US`, `_MIN_KB`). The count
   starts when the collection starts: counting from the previous
   collection gave every Rails collection a long second slice (GC time
   -35%, pause p99 x2) and was rejected. `Visitor::scan_range` skips
   1024-word chunks without heap words (`JDRUBY_GC_RANGE_FAST=0` off).
   Numbers: bench/gc/README.md round 14.

## Next (not done; in order of expected gain)

* **Stack scan once per collection** (gcx4 data): each failed termination
   attempt rescans the whole stack (26k words on Rails). Fewer, longer
   slices cut GC time per window from 541 to 322-363 ms, which bounds what
   a stack watermark or return barrier can win. It needs precise frame
   maps, or a barrier on writes through env pointers into frames below
   the watermark.
* **NOREF Array strategy** (asked of yj11, chat 25978): an Array of
   immediates only (nil, true, false, fixnum, flonum, static symbols)
   needs no marking at all; today a nil-padded sparse array is scanned
   word by word.

* **Typed payloads inline, no finalizer** (runtime obj.rs `RTyped`, owner:
   object-layout lane): removes about 1450 mallocs, frees and finalizer
   header reads per request and lets helper threads sweep every block.
   Expected: a third of `sweep_one`, most of mimalloc's 5.6%.
* **Lock-free allocation slow path**: per-thread block lists refilled in
   batches so a hole switch takes no heap lock (rt24's `JDRUBY_GC_LOCAL_HOLES`
   covers holes of the current block only). See the A/B table in
   bench/gc/README.md round 12.
* **End bits only for survivors**: `close_tlab`/`record_ends` writes an end
   bit per allocated object (0.7% of CPU); only survivors need one if
   `find_end` also stops at the next start bit.
* **Mostly-copying nursery** (pin what conservative roots name, copy the
   rest out of nursery blocks in a single pause): removes the young sweep,
   keeps old space dense, makes holes whole blocks. Needs precise frame
   liveness first to keep pauses and pin counts low.
* **Containers** (lead's request): range barrier for bulk copies, no
   barrier for young owners, card scanning proportional to dirty cards
   exist for large holders; what is missing is the embedding contract with
   the layout owner (size classes via `alloc(size)` are already exact;
   `try_extend` covers growth).

## Consequences

* Dense blocks keep their small holes unused until a full sweep finds them
  sparse again: old space is a few percent larger, young blocks are swept
  cheaply and holes are larger.
* `Heap::aged_pending` must be empty before a collection starts; every path
  that starts one goes through `finish_sweep`, which calls `unage_pending`.
  `JDRUBY_GC_VERIFY` and `JDRUBY_GC_YSWEEP=2` cover the new invariants.
* gcx5 (`JDRUBY_GC_UNAGE_LAZY`, default on): the terminating pause of a young
  collection no longer writes the survivors' headers. `aged_pending` now has
  two passes: headers (`unage_headers`, 1024 per allocation slow path from
  `Heap::aged_hdr` on; forced by `pause_begin` and by the bitmap pass) and
  then the mark bitmap (`unage_pending`, after the sweep, as before). Until
  its header pass a survivor carries `GC_MARK | GC_AGING` with no collection
  running, the state aging objects already have between two pauses of an
  incremental young collection. Two rules follow, both found the hard way:
  a survivor remembered in that window (a store of a young value into it)
  must not be promoted (premature promotion of request-scoped holders: 359k
  vs 36k promoted objects per Rails run) and must not stay a root either
  (mark phase 417-437 vs 245-250 ms per run): it loses `GC_REM` with its marks,
  and the young collector drops a remembered-set entry that names a white
  young object (`rescan_entry_inner`). The estimate `finish_cost_ns` still
  comes off every slice's budget: it paces marking.
* gcx5: weak tables. The runtime's weak callbacks ran over whole tables in
  every terminating young pause. `jdruby_gc::WeakTable` (skip a table with
  no young entry) and `WeakCtx::young_gc` / `stays_young` (tables that list
  their young entries: the global method cache, the exivar table) make that
  work proportional to young entries. A new weak table should use one of
  the two; `JDRUBY_GC_WEAK_YOUNG=0` restores full walks.
