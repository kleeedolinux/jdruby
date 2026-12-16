# ADR 0004: concurrent marking for old-generation cycles

Status: implemented by rt23 behind `JDRUBY_GC_CONCURRENT=1` (default off;
see "Status of the switch" at the end). Proposed by rt18 (text kept below
as "Original proposal"); the implementation departs from it in two places
(marks stay in the header; a fence protocol), explained here.

## Context

* Full ("old") cycles were incremental, not concurrent: `Cycle::Clearing`
  then `Cycle::Marking` ran in mutator slices (`cycle_step`, collect.rs, from
  the allocation slow path, `slice_ns` 300 us), so every unit of old-cycle
  work was taken from mutator time. Rails: 24-30 full cycles per 20 s.
* Barrier = incremental update (Dijkstra-style, post-write), emitted by
  compiled code (baseline + LLVM), the C API and the runtime: a holder with
  `GC_MARK` and without `GC_REM` that receives a reference to an object
  without `GC_MARK` (or with `GC_AGING`) is remembered (or its card is
  dirtied). There is no pre-write hook and no fence in the barrier.
* `GC_MARK` means "old" between cycles and "marked in this cycle" during
  one (the clearing phase drops it from old objects).

## Decision

1. **Incremental update kept, barrier sites unchanged.** (As proposed.)

2. **Marks stay in the header; markers write them atomically.** The
   proposal moved cycle marks to the bitmaps and kept the header bit as
   "old". That is unsound with the existing inline barrier: during a cycle
   an old object that is not yet marked would carry `GC_MARK` (= old), so a
   store of it into a black old holder passes the fast path's target test
   ("target has `GC_MARK`: nothing to do") and is never remembered; if the
   only other path to it is then cut, it is freed while reachable. Fixing
   that needs a barrier change at every site (three owners), which the
   ADR wanted to avoid. So the clearing phase stays (it is STW slice work,
   a bitmap-driven header pass) and the header bit keeps both meanings.
   What changes is how marks are written:
   * markers set `GC_MARK` with an atomic OR on **byte 1** of the header (the
     GC byte) and the bitmap bit with an atomic OR on its word, bitmap first
     (`Visitor::mark_conc`), and never write any other header byte;
   * mutator code must not rewrite byte 1 with a plain read-modify-write of
     the whole word (`hdr(v).flags |= FL_FROZEN` can write back a stale GC
     byte and drop a concurrent mark). Every such site goes through
     `jdruby_gc::fl_set` / `fl_clear` (u16 store to bytes 2..4) or
     `set_kind_bits` (u32 store to bytes 4..8), same cost as before (main
     25069, option A). GC-internal mutator-side updates (`remember_slow`,
     `card_slow`, `pin_permanent`, `set_finalizable`, `adopt_buffer`) are
     atomic RMWs.
   * `JDRUBY_GC_VERIFY` in concurrent cycles checks at termination that every
     block object marked in the bitmap carries `GC_MARK` in its header
     (`check_header_marks`): a dropped mark aborts with the object described.

3. **Store/mark ordering: fences.** The barrier is "store the field, then
   load the holder's flags" without a fence. On x86 (TSO) the store may
   still sit in the mutator's store buffer when a marker that just set the
   holder's `GC_MARK` reads the field: the mutator's flag load saw no mark
   (no remember), the marker saw the old field value (lost reference).
   Rule: a marker never traces an object it marked since its last
   process-wide memory barrier. Objects it marks wait in a "fresh" list;
   when it has nothing ready it calls `conc::fence`
   (`membarrier(MEMBARRIER_CMD_PRIVATE_EXPEDITED)`: every CPU running a
   thread of the process executes a full barrier; fallback: an `mprotect`
   TLB shootdown, then a 100 us sleep) and the fresh list becomes ready.
   Objects handed over by a pause are ready at once (the pause was a
   handshake). Cost: one fence per BFS layer of the marker's frontier
   (`JDGC concurrent ... fences=` in the census). The same holds for
   buffers read through their owner: a trace hook marks a buffer
   (`visit_derived`) and then reads its slots (`visit_slice`,
   `visit_pairs`) in the same call, so in a marker every slice outside the
   object being traced becomes a range of the next round (`ranges_fresh`,
   scanned after the next fence).

4. **Concurrent phase.** Marker threads (`JDRUBY_GC_MARKERS`, default 1,
   at most 8; own threads, not the sweeper pool: sweepers hold the heap
   lock per batch, markers must never take it) drain a shared chunked queue
   (`conc::Q`: grey objects, ranges, pause-only objects; with more than one
   marker each takes a share). A pause takes all of it back
   (`conc::take`: sets `STOP`, waits until no marker is inside
   `conc_mark`), works, and hands the rest back (`conc::give`).
   Slices (`cycle_step`) with the switch on: take the work back, queue the
   remembered objects for the markers (`retrace_push`, dirty cards become
   ranges), trace in the pause only what markers may not (`stw_filter`),
   and attempt termination when nothing is grey. The allocation slow path
   runs no slice while markers have work (`conc::working`), except for a
   runaway mutator (allocation since the cycle start > 8 x a quarter of the
   old-space budget): then the slice drains in mutator time as before
   (`conc::ASSIST`, counted as `assists=`). Unbounded slices
   (`collect_locked`, `GC.start`) drain in the pause.

5. **What a marker may trace (per kind).** A trace hook running
   concurrently reads objects a mutator changes. Rules:
   * references: a marker marks only exact object starts (`Index::find`);
     any other word read racily is ignored;
   * slices (`visit_slice`, `visit_pairs`): clamped to the object holding
     their first word (`conc_clamp`): a new length read with an old buffer
     cannot read past the buffer; a slice outside every heap object, or in
     a buffer allocated during marking (fresh, so unmarked, so the barrier
     records no store into it until a pause marks it), sends the traced
     object to a pause;
   * no memory a marker may read is freed during a cycle: no young
     collection runs in a cycle, the sweep finished before it, replaced
     buffers are kept (`retire_buffer` -> `retired_cycle`), large objects
     only grow (in place, under the index write lock; markers read sizes
     under the read lock and release it every 2048 objects);
   * kinds traced concurrently (`set_kind_concurrent`, defaults): Object
     (slot count fixed at allocation), String (buffer pointer only),
     Array, Hash (buffers in the GC heap: a swapped buffer is either
     barriered, the owner is remembered and retraced, or adopted,
     `adopt_buffer` dirties all its cards during marking and they are
     scanned in a pause), Float, Bignum, Range, Proc, Env (fixed length),
     Exception, Internal (method entries, crefs, ivar buffers, backtraces,
     buffers);
   * traced in pauses only: Class / Module / IClass (Rust method and
     constant tables), every typed kind (Rust or C structures, `dmark`),
     frame objects (`FL_STACK`: their frame may be gone later; always traced
     in the pause that found them), anything a clamp could not place.
     Shape transitions need nothing: an Object's inline slot count never
     changes, ivars beyond it live in an ivar buffer (Internal).

6. **Start and termination.** Start = the existing first marking step at the
   end of Clearing (roots, stacks, pins), then the grey objects go to the
   markers. Termination = the existing attempt (remembered sets, root
   providers, every stack, drain in the pause, at most 8 bounded attempts,
   then an unbounded one), now usually with little left to drain. Weak
   references, finalizers, `retired_cycle`: `cycle_finish`, unchanged.

7. **Allocation during the cycle: white** (unchanged), not black: a new
   object survives if a pause finds it (stack) or a barrier records the
   store that published it into a black object. Young collections still
   do not run during a cycle (unfinished: item "young during cycle").
   **Markers never mark or trace an object allocated since marking started
   ("fresh")**: a marker may reach one before it is initialised (the
   allocators set the start bit before the header: `init_obj`, the
   baseline and LLVM inline bump paths) or only through a stale word (a
   slot beyond an Array's length, a dead slot in a dirty card, that held a
   dead object at the same address). Block allocation tags the lines it
   hands to a TLAB during marking with line mark `LM_FRESH` (2; nonzero =
   in use for the allocator, the sweep recomputes line marks), the open
   TLAB regions are tagged at the marking-start pause, large allocations
   are recorded in `conc::FRESH_LARGE`. A marker that reaches a fresh
   object records it (`fresh_refs=`); the next pause marks it
   (`visit_value`). Complete because a fresh object is reachable only
   through roots (pauses scan them) or through a store made during the
   cycle into an object that was black (barrier: retraced in a pause),
   grey or white (traced later, by a marker that records it, or a pause).

7b. **Barrier deltas.** Slices run when the markers are out of work; a
   slice queues the remembered objects (`retrace_push`), drains them within
   its budget and attempts termination; what does not fit goes back to the
   markers. `JDRUBY_GC_CONC_DELTA=1` (default off) hands a big delta (more
   than `JDRUBY_GC_CONC_DRAIN` = 2048 grey objects + 16 per range, at most
   8 times per cycle) to the markers without draining: with it,
   alloc_churn under `JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1
   JDRUBY_GC_CONC_STRESS=1` failed 4 of 24 runs (one "reachable object
   unmarked"), 0 of 24 without; cause not found.

7c. **Clearing by the markers (`JDRUBY_GC_CONC_CLEAR=1`, default off).**
   `conc_clear` drops the previous cycle's marks with atomic writes while
   mutators run; a barrier that read the old `GC_MARK` can then set
   `GC_REM` / `GC_CREM` on an already cleared object, so the
   marking-start pause clears the bits of every remembered-set entry it
   drops (that part is on in both modes). Still OFF by default: with it,
   tests/lang/16_gc_stress/alloc_churn.rb under `JDRUBY_GC_STRESS=1
   JDRUBY_GC_VERIFY=1 JDRUBY_GC_CONC_STRESS=1` in tiers 1/2 lost header
   marks (bitmap bit set, `GC_MARK` gone, objects marked by a pause, lost
   between the marking-start pause and the next slice); a phase assertion
   showed `conc_clear` never runs after marking starts. Cause not found.

8. **fork.** `pthread_atfork` prepare stops the markers (they return their
   work to the queue); the child has no markers (`conc::on()` is false
   there) and finishes the cycle in slices from the queue.

9. **Other cases.** Thread creation / exit: unchanged (an exiting thread's
   remembered set goes to the global one; new threads are scanned at
   termination). Conservative pins: only in pauses. Evacuation: off while
   the switch is on (candidates are bitmap-only marks).

## Verification

* Unit tests (tests.rs): `concurrent_cycle_with_mutation` (payloads moved
  from untraced into traced nodes while the marker runs; verifier on every
  cycle) and `concurrent_cycle_with_mutation_stress`
  (`JDRUBY_GC_CONC_STRESS`: the marker sleeps / yields at random points).
* `JDRUBY_GC_CONC_STRESS=1` in any run; `JDRUBY_GC_VERIFY=1` (every
  reachable object marked + `check_header_marks`).

## Open items

* Young collections during a concurrent cycle (markers parked at a
  safepoint, promote-black).
* Clearing is still a mutator-time slice phase (a bitmap-driven header
  pass); removing it needs the barrier change of item 2.
* Fences per BFS layer: a long linked chain costs one fence per element.

## Status of the switch

Landed default OFF (rt23). Gate of the frozen binary with the switch ON
(bench/gc/rt23_gate.sh): conform tiers 0/1 all pass, tier 2 and the
stress+verify+conc-stress runs only load timeouts (box load 30-60), stdlib,
gem_rails_app, crash campaign app_flow 80 (0 crashes) and the mailer loop
3000 (0), rails-new x20 with the hash / large-card checks, unit tests x10,
a 10-minute Rails soak with the verifier on every full cycle and every 50th
young collection (0 failures). Rails (lane, 3 rounds): GC time -8%,
mutator time in marking slices -47%, GC heap resident -15%, peak RSS -20 to
-30 MB, req/s unchanged within noise. Against: bench.py binary_trees 0.39 ->
0.55 s on the lane (the marker shares the lane's 4 cores with the
mutator; off the lane 0.87 vs 0.90 s), all-pause p999 0.93 -> 1.3 ms.
Flipping the default is the CTO's call (bench/gc/README.md round 11).

## Original proposal (rt18)

Split `GC_MARK` (header = old, cycle marks in bitmaps), N GC threads
draining a gray queue, STW start and remark, young collections during the
cycle with promote-black, weak processing at remark, fork handling,
`JDRUBY_GC_CONCURRENT=1` default off until gated. Prerequisite then: the
rails-new dangling Hash key (fixed since, crash1/rt22).
