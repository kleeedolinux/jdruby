//! Marking, weak processing and sweeping.
//!
//! Two kinds of collection, both driven from the allocation slow path:
//!
//! * **Young** (stop-the-world, `collect_young`): sticky mark bits, `GC_MARK`
//!   doubles as the "old" bit. Starts from the roots plus the remembered set
//!   (old objects that had a young object stored into them, recorded by
//!   `write_barrier`). Its cost is roots + remembered objects + young
//!   survivors; nothing in it walks the whole heap (young blocks are listed in
//!   `Heap::young_blocks`, the sweep is lazy).
//! * **Full** (incremental, `step` / `full_sync`): a cycle runs in short
//!   stop-the-world slices interleaved with the mutator, in three phases:
//!   `Clearing` (drop `GC_MARK`/`GC_REM` of every object and clear the mark
//!   bitmaps, a bounded number of blocks per slice), `Marking` (trace grey
//!   objects under a time budget) and termination (rescan all roots, drain
//!   the barrier buffers and finish marking in the same pause; if that does
//!   not fit the budget, marking continues in later slices). No young
//!   collection runs while a cycle is in progress; objects allocated during
//!   the cycle start white and survive only if reached.
//!
//! **Barrier choice: incremental update (Dijkstra/Steele), not SATB.** The
//! runtime's barrier contract is a post-store `write_barrier(obj, new)` (no
//! old value), already emitted by codegen and called by every setter, buffer
//! write and C API store. With marks cleared at the start of a cycle, the
//! existing generational condition "obj has `GC_MARK`, not `GC_REM`, and
//! `new` has no `GC_MARK`" is exactly "a black or grey object receives a
//! white reference": the object is put on the remembered set and retraced in
//! the next slice. So the barrier is unchanged (idle cost: none beyond the
//! generational check; active cost: the same remember slow path, retrace of
//! the remembered object). SATB would need the overwritten value at every
//! store site (codegen ABI, every Rust setter, C extensions that memcpy) and
//! would still need stack rescans because stacks are not barriered. The
//! price of incremental update is the termination rescan of stacks and root
//! providers, which is bounded by stack depth and root-table size.
//!
//! **Why slices on the mutator thread, not background marking threads.**
//! Trace hooks are Rust code in several crates and C `dmark` functions of
//! extensions; they read structures (array buffers + length, hash tables,
//! C structs) that the mutator modifies without synchronisation. Tracing
//! them concurrently would read torn states (a new length with an old
//! buffer). Every point where a slice runs (allocation slow path) is a point
//! where the stop-the-world collector already traced the heap, so slices
//! are exactly as safe as before. Other OS threads are stopped for a slice.
//!
//! Bounding slices: the budget counts visited slots, not objects, and during
//! incremental marking a `visit_slice` of more than 2048 slots inside a
//! large object is queued as a range and scanned 1024 slots at a time
//! (`Visitor::scan_range`, each word checked to be an exact object start).
//! Remembered objects are retraced whole (`retrace`), except large objects
//! remembered through the slot-aware barrier (`write_barrier_slot` /
//! `remember_slots`), which is what the runtime uses for Array element
//! storage: those carry one card byte per 512 bytes in front of the object
//! (`heap::card_prefix`), are entered in the remembered set with tag bit 0
//! and `GC_CREM`, and only their dirty cards are scanned (`scan_cards`,
//! every word checked to be an exact object start because a card may cover
//! stale slots). A young pause that traces an old large object's slice and
//! finds aging objects there dirties their cards instead of re-remembering
//! the owner (`visit_slice_carded`). Young pauses are bounded by sizing the
//! young space to the pause target (`adapt_young_limit`).
//!
//! During a full cycle, dirty cards are not scanned inside the slice that
//! takes them from the remembered set: each run of dirty cards becomes a
//! budgeted range (`scan_cards` -> `Visitor::ranges`), and retraced objects
//! queue their big slices too (`retrace`), so one remembered big Array or
//! Hash cannot lengthen a slice. Growth of an old container's large buffer
//! (`adopt_buffer`, lib.rs) makes the new buffer old and carries the old
//! buffer's card bytes over instead of remembering the owner, which would
//! retrace every element in the next pause. Hash tables keep their entries
//! in such buffers too (runtime hash.rs; `Visitor::visit_pairs`).
//!
//! `JDRUBY_GC_TRACE_US=<us>`: every pause longer than that is printed with
//! its phase breakdown, remembered-set size, minor faults and involuntary
//! context switches of the collecting thread, plus remembered-set entries
//! that took more than a quarter of it and (once) backtraces of whole-Array
//! remembers of big arrays. Pauses are also logged in thread CPU time
//! (census line `JDGC pauses cpu`), which separates GC work from the OS
//! descheduling the collecting thread on a loaded machine.
//!
//! Aging (young collections): a young object reached for the first time gets
//! `GC_AGED` + `GC_AGING` and is marked; at the end of the pause its header
//! mark is dropped again (the mark bitmap bit stays until the lazy sweep of
//! its block, which keeps it alive and then clears the bit, so it stays
//! young). A young object that already has `GC_AGED` is promoted. Any traced
//! object that stays old and refers to an aging object is remembered again.
//!
//! Lazy sweeping: a collection only lists blocks to sweep (`Heap::sweep`);
//! the allocator sweeps them when it needs a block or a little on every slow
//! path. Every pending sweep is finished before the next collection marks, so
//! marking never sees dead, unswept objects.
//!
//! Invariants:
//! * Between collections no old object points to a young object unless it is
//!   in some remembered set; during a cycle no black object points to a white
//!   one unless it is in some remembered set.
//! * Conservative roots may point anywhere into an object; they mark and pin
//!   it (`GC_PINNED`, cleared at the start of the next collection;
//!   evacuation skips pinned and `GC_NOMOVE` objects).
//! * Weak slots are cleared after marking and before any finalizer runs;
//!   each dead object is finalized exactly once, in the sweep that frees it.

use crate::block::*;
use crate::heap::{free_large, retire, Heap, Index, EXTERNAL, GLOBAL_REMSET, INDEX};
use crate::thread::{capture, current, resume_world, stop_world, ThreadRec, Threads, NREGS};
use crate::*;
use std::collections::HashSet;
use std::sync::MutexGuard;
use std::time::Instant;

/// Pause kinds (for the pause log).
pub const P_YOUNG: u8 = 0;
pub const P_CLEAR: u8 = 1;
pub const P_SLICE: u8 = 2;
pub const P_TERM: u8 = 3;
pub const P_SYNC: u8 = 4;
pub const PAUSE_NAMES: [&str; 5] = ["young", "clear", "mark", "term", "sync"];

/// Phase timers (ns, cumulative, inside pauses except `PH_LAZY_SWEEP`).
pub const PH_STOP: usize = 0;
pub const PH_REMSET: usize = 1;
pub const PH_ROOTS: usize = 2;
pub const PH_STACKS: usize = 3;
pub const PH_MARK: usize = 4;
pub const PH_WEAK: usize = 5;
pub const PH_SWEEP: usize = 6;
pub const PH_CLEAR: usize = 7;
pub const PH_LAZY_SWEEP: usize = 8;
pub const PH_EVAC: usize = 9;
/// Lazy sweeping done by background sweepers (off the mutator).
pub const PH_BG_SWEEP: usize = 10;
/// Pause bookkeeping: remembered-set hand-over, TLAB retirement, unpinning,
/// deferred remembered bits.
pub const PH_MISC: usize = 11;
pub const NPHASES: usize = 12;
pub const PHASE_NAMES: [&str; NPHASES] = ["stop", "remset", "roots", "stacks", "mark", "weak", "sweep", "clear", "lazy_sweep", "evac", "bg_sweep", "misc"];

/// State of the incremental full cycle.
pub enum Cycle {
    Idle,
    Clearing { blocks: Vec<usize>, next: usize, large: Vec<usize> },
    /// `ranges`: queued big slices (inside large objects) still to scan.
    /// `roots_pending`: a root provider left list entries for a later slice
    /// (`Visitor::root_quota`).
    Marking { stack: Vec<*mut Header>, ranges: Vec<(usize, usize)>, attempts: u32, roots_pending: bool },
    /// An incremental young collection is marking (see `collect_young`).
    Young(Box<YoungState>),
}

/// Marking state of an incremental young collection between its pauses.
pub struct YoungState {
    stack: Vec<*mut Header>,
    ranges: Vec<(usize, usize)>,
    aging: Vec<*mut Header>,
    rem: Vec<*mut Header>,
    new_large: HashSet<usize>,
    /// remembered-set entries not processed yet
    pend: Vec<usize>,
    /// card scan of a large object interrupted by the budget: (object, next card)
    card_cur: Option<(usize, usize)>,
    card_tag: u8,
    /// `Visitor::epoch` of this collection
    epoch: u64,
    /// a root provider left list entries for a later pause
    roots_pending: bool,
    tenure: bool,
    marked: u64,
    attempts: u32,
}

/// Work limit of one pause: a deadline and/or a number of objects.
pub struct Budget {
    deadline: Option<Instant>,
    work: usize,
    tick: usize,
}
impl Budget {
    pub fn unlimited() -> Budget {
        Budget { deadline: None, work: usize::MAX, tick: 0 }
    }
    pub fn new(ns: u64, work: usize) -> Budget {
        Budget { deadline: Instant::now().checked_add(std::time::Duration::from_nanos(ns)), work, tick: 0 }
    }
    /// Spend `n` units; true when the budget is exhausted.
    #[inline]
    fn spend(&mut self, n: usize) -> bool {
        self.work = self.work.saturating_sub(n);
        if self.work == 0 {
            return true;
        }
        self.tick += n;
        if self.tick >= 256 {
            self.tick = 0;
            if let Some(d) = self.deadline {
                return Instant::now() >= d;
            }
        }
        false
    }
}

/// Passed to trace callbacks and root providers.
pub struct Visitor {
    stack: Vec<*mut Header>,
    idx: *const Index,
    /// young collection: age first-time survivors instead of promoting them
    young: bool,
    /// young collection that promotes first-time survivors too (adaptive
    /// tenuring, `Heap::tenure_all`)
    tenure: bool,
    /// object being traced (null for roots)
    cur: *mut Header,
    /// objects aged in this collection (marks dropped after the pause)
    aging: Vec<*mut Header>,
    /// staying-old objects that refer to aging ones (remembered afterwards)
    rem: Vec<*mut Header>,
    /// objects pinned in this collection (unpinned at the next one)
    pinned: Vec<*mut Header>,
    /// verifier mode: marks go to this set; reachable objects without
    /// `GC_MARK` are collected in `missing`
    verify: Option<HashSet<usize>>,
    missing: Vec<(usize, usize)>,
    /// slots visited through `visit_slice` (budget accounting)
    work: usize,
    /// incremental marking: big slices are queued in `ranges`, not visited
    split: bool,
    /// (address, words | stride << RANGE_STRIDE_SHIFT): stride 0 = words
    /// of unknown type (cards), else records of `stride` words whose first
    /// one (stride 1) or two (stride > 1) are Values
    ranges: Vec<(usize, usize)>,
    /// evacuation candidates exist in this cycle (see "Evacuation")
    evac: bool,
    /// the whole cycle runs in this pause: non-heap slots of traced objects
    /// may be recorded instead of pinning their targets
    stw: bool,
    /// slots referring to candidates: in the heap / outside it
    slots: Vec<(usize, usize)>,
    nh: Vec<(usize, usize)>,
    /// verifier: (forwarded object, referrer) still referenced
    fwd_refs: Vec<(usize, usize)>,
    /// young collection: large objects that got `GC_MARK` in this pause
    /// (so a marked large object not in here was old before the pause)
    new_large: HashSet<usize>,
    /// incremental young collection: entries of `rem` do not get
    /// `GC_REM`/`GC_CREM` until the collection ends (`young_finish`), so the
    /// mutator's barrier keeps recording stores into them meanwhile
    defer_rem: bool,
    /// young collection: card value of cards kept dirty in this collection
    /// (see `scan_cards_from`); 1 otherwise
    card_tag: u8,
    /// young collection: its id (`epoch`), the number of root-list
    /// entries providers may still visit in this pause (`root_quota`), and
    /// whether one left entries for a later pause
    epoch: u64,
    root_quota: usize,
    roots_incomplete: bool,
    /// objects traced by drains inside card scans (`scan_cards_from`), added
    /// to the collection's `marked` count by the caller
    marked_extra: u64,
}

/// Root-list entries a pause with budget `b` may visit (`Visitor::root_quota`):
/// unbounded for pauses that must finish (no deadline, or a far one).
fn root_quota_for(h: &Heap, b: &Budget) -> usize {
    let long = match b.deadline {
        None => b.work == usize::MAX,
        Some(d) => d.saturating_duration_since(Instant::now()) > std::time::Duration::from_millis(100),
    };
    if long {
        usize::MAX
    } else if h.cfg.stress {
        64
    } else {
        ROOT_QUOTA
    }
}

/// Id of the running full cycle (`Visitor::epoch`; young ids are small).
fn full_epoch(h: &Heap) -> u64 {
    (h.stats.full_collections + 1) | 1 << 63
}

/// Root-list entries a bounded young pause visits (`Visitor::root_quota`):
/// a young entry costs ~100 ns (header miss + push).
const ROOT_QUOTA: usize = 2048;

/// Most objects one young collection ages (`Visitor::mark`); the rest of
/// its first-time survivors are promoted. Bounds the unmarking loop of
/// `young_finish` (~3 ns per object).
const AGING_CAP: usize = 32 << 10;
/// `JDRUBY_GC_AGING_CAP=<objects>` overrides `AGING_CAP` (experiments).
pub static AGING_CAP_N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(AGING_CAP);

const RANGE_STRIDE_SHIFT: u32 = 56;
const RANGE_WORDS: usize = (1 << RANGE_STRIDE_SHIFT) - 1;

/// Header of an evacuated object's old copy: kind `Free`, a GC-bit
/// combination no live object has; `class` holds the new address.
pub(crate) const FWD: u64 = GC_LARGE | GC_REM | GC_PINNED;
#[inline(always)]
pub(crate) unsafe fn is_fwd(p: *mut Header) -> bool {
    (*p).flags == FWD
}
/// `p` (a block object) lies in an evacuation candidate block.
#[inline(always)]
unsafe fn in_cand(p: *mut Header) -> bool {
    (*p).flags & GC_LARGE == 0 && *evac_flag(block_of(p as usize)) != 0
}
/// Marked in the running cycle (candidates are marked in the bitmap only).
#[inline]
unsafe fn is_marked(p: *mut Header) -> bool {
    (*p).flags & GC_MARK != 0 || (in_cand(p) && bm_get(block_of(p as usize), OFF_MARK_BM, granule(p as usize)))
}

impl Visitor {
    fn new(idx: *const Index, young: bool, stack: Vec<*mut Header>) -> Visitor {
        Visitor {
            evac: false,
            stw: false,
            slots: Vec::new(),
            nh: Vec::new(),
            fwd_refs: Vec::new(),
            new_large: HashSet::new(),
            defer_rem: false,
            card_tag: 1,
            epoch: 0,
            root_quota: usize::MAX,
            roots_incomplete: false,
            marked_extra: 0,
            stack,
            idx,
            young,
            tenure: false,
            cur: core::ptr::null_mut(),
            aging: Vec::new(),
            rem: Vec::new(),
            pinned: Vec::new(),
            verify: None,
            missing: Vec::new(),
            work: 0,
            split: false,
            ranges: Vec::new(),
        }
    }
    /// A young collection (not the verifier): roots known to point to old
    /// objects may be skipped (see `is_old`).
    #[inline]
    pub fn is_young(&self) -> bool {
        self.young && self.verify.is_none()
    }
    /// A nonzero id of the running collection (young or full), the same in
    /// every pause of one incremental collection; 0 for the verifier. A root
    /// provider with a long push/truncate list may remember how far it got
    /// in this collection: entries it visited stay marked until it ends.
    #[inline]
    pub fn epoch(&self) -> u64 {
        if self.verify.is_none() { self.epoch } else { 0 }
    }
    /// How many of the `n` list entries a root provider has left to visit it
    /// may visit in this pause (`n` unless an incremental young pause is
    /// bounding root scanning); the rest must be visited in a later pause of
    /// the same collection (`epoch`).
    #[inline]
    pub fn root_quota(&mut self, n: usize) -> usize {
        let q = n.min(self.root_quota);
        self.root_quota -= q;
        if q < n {
            self.roots_incomplete = true;
        }
        q
    }
    /// In a young collection: `v` is an immediate or an object that is (or
    /// becomes at the end of this pause) old. Old objects are freed only by
    /// full cycles, so a root provider may skip such roots in later young
    /// pauses, as long as the root slot itself is not overwritten.
    #[inline]
    pub fn is_old(&self, v: Value) -> bool {
        !v.is_heap() || unsafe { (*v.as_ptr()).flags } & (GC_MARK | GC_AGING) == GC_MARK
    }
    /// A precise reference held in `*s` (immediates are ignored). The slot
    /// may be updated if the object is evacuated: it must stay a Value slot
    /// of its owner until the end of the cycle (heap memory) or until the
    /// end of this pause (other memory). The common case for trace hooks.
    #[inline]
    pub fn visit_slot(&mut self, s: &mut Value) {
        let v = *s;
        if !v.is_heap() {
            return;
        }
        unsafe {
            let p = v.as_ptr();
            if self.evac && in_cand(p) {
                self.note(s as *mut Value as usize, p, 0);
            }
            if self.verify.is_some() && is_fwd(p) {
                self.fwd_refs.push((p as usize, self.cur as usize));
                return;
            }
        }
        self.visit_inner(v);
    }
    /// A pointer `*s` to byte `off` of an object (e.g. a buffer's data
    /// pointer: `off` = 24); updated like `visit_slot`. Null is ignored.
    pub unsafe fn visit_derived(&mut self, s: *mut usize, off: usize) {
        let a = *s;
        if a == 0 {
            return;
        }
        let p = (a - off) as *mut Header;
        if self.evac && in_cand(p) {
            self.note(s as usize, p, off);
        }
        if self.verify.is_some() && is_fwd(p) {
            self.fwd_refs.push((p as usize, self.cur as usize));
            return;
        }
        self.visit_inner(Value(p as u64));
    }
    /// `n` precise Value slots starting at `p` (see `visit_slot`).
    #[inline]
    pub unsafe fn visit_slots(&mut self, p: *mut Value, n: usize) {
        for i in 0..n {
            self.visit_slot(&mut *p.add(i));
        }
    }
    /// A slot `s` refers to candidate `p`: record it, or pin `p` when the
    /// slot cannot be updated at the end of the cycle. Heap slots stay
    /// valid (nothing is freed during a cycle); a non-heap slot is valid
    /// only in this pause, which is fine for root providers (rescanned in
    /// the terminating pause) and for single-pause cycles.
    #[cold]
    unsafe fn note(&mut self, s: usize, p: *mut Header, off: usize) {
        if (*self.idx).find(s, true).is_some() {
            self.slots.push((s, off));
        } else if self.cur.is_null() || self.stw {
            self.nh.push((s, off));
        } else {
            self.pin(p);
        }
    }
    #[inline]
    unsafe fn pin(&mut self, p: *mut Header) {
        if (*p).flags & GC_PINNED == 0 {
            (*p).flags |= GC_PINNED;
            self.pinned.push(p);
        }
    }
    /// A precise reference whose holder cannot be updated (a copy of the
    /// Value, a C `dmark` callback): the object is marked and, if it is an
    /// evacuation candidate, pinned for this cycle.
    #[inline]
    pub fn visit_value(&mut self, v: Value) {
        if v.is_heap() {
            unsafe {
                let p = v.as_ptr();
                if self.evac && in_cand(p) && self.verify.is_none() {
                    self.pin(p);
                }
                if self.verify.is_some() && is_fwd(p) {
                    self.fwd_refs.push((p as usize, self.cur as usize));
                    return;
                }
            }
        }
        self.visit_inner(v);
    }
    #[inline]
    fn visit_inner(&mut self, v: Value) {
        if v.is_heap() {
            unsafe {
                if (cfg!(debug_assertions) || CHECK.load(Ordering::Relaxed)) && (*self.idx).find(v.0 as usize, false).is_none() {
                    self.bad_ref(v);
                }
                let p = v.as_ptr();
                self.mark(p);
                if self.young && (*p).flags & GC_AGING != 0 {
                    let c = self.cur;
                    if !c.is_null() && (*c).flags & (GC_AGING | GC_REM) == 0 {
                        if !self.defer_rem {
                            (*c).flags |= GC_REM;
                            self.rem.push(c);
                        } else if self.rem.last() != Some(&c) {
                            self.rem.push(c);
                        }
                    }
                }
            }
        }
    }
    /// A precise reference that is not an object start (`JDRUBY_GC_CHECK`):
    /// report it with its holder and abort.
    #[cold]
    #[inline(never)]
    unsafe fn bad_ref(&self, v: Value) -> ! {
        let a = v.0 as usize;
        let c = self.cur;
        eprintln!("JDGC check: precise reference {a:#x} is not an object (young={} verify={})", self.young, self.verify.is_some());
        if (*self.idx).chunk_of(a).is_some() {
            let b = block_of(a);
            eprintln!(
                "  in block {b:#x}: start_bit={} mark_bit={} line_mark={} free_lines={} young={} list_state={} released={}",
                a - b >= DATA_START && bm_get(b, OFF_START_BM, granule(a)),
                a - b >= DATA_START && bm_get(b, OFF_MARK_BM, granule(a)),
                *line_marks(b).add((a - b) / LINE_SIZE),
                *free_lines(b),
                *young(b),
                *list_state(b),
                *released_flag(b)
            );
            eprintln!("  words at it: {:#x} {:#x} {:#x}", *(a as *const u64), *((a + 8) as *const u64), *((a + 16) as *const u64));
            eprintln!("  dead object's class (if still valid): {}", describe_class(*((a + 8) as *const u64)));
        } else {
            eprintln!("  outside the block heap (large object space or not GC memory)");
        }
        if c.is_null() {
            eprintln!("  held by a root (provider or stack)");
        } else {
            eprintln!(
                "  held by {:#x} kind={} sub={} flags={:#x} class={:#x}",
                c as usize,
                (*c).kind_bits(),
                (*c).flags >> jdruby_abi::FL_KIND_SHIFT,
                (*c).flags,
                (*c).class.0
            );
            for i in 0..8 {
                eprint!(" {:#x}", *((c as *const u64).add(i)));
            }
            eprintln!();
            eprintln!("  holder class: {}", describe_class((*c).class.0));
            if (*c).kind_bits() == 7 {
                // Array: element classes (GcVec at +24: ptr, len u32)
                let p = *((c as *const u64).add(3)) as *const u64;
                let n = *((c as *const u32).add(8)) as usize;
                for i in 0..n.min(16) {
                    let w = *p.add(i);
                    let d = if w & 7 == 0 && w > 4096 && (*self.idx).find(w as usize, false).is_some() {
                        describe_class(*((w + 8) as *const u64))
                    } else if w & 7 == 0 && w > 4096 {
                        "DANGLING".to_string()
                    } else {
                        "immediate".to_string()
                    };
                    eprintln!("    [{i}] {w:#x} {d}");
                }
            }
        }
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
        std::process::abort()
    }
    /// `n` consecutive precise Value slots starting at `p` (see
    /// `visit_slot`), with budget accounting and range splitting.
    pub unsafe fn visit_slice(&mut self, p: *mut Value, n: usize) {
        if self.split && n > 2048 {
            // incremental marking: queue big ranges inside large objects
            let a = p as usize;
            if let Some((&s, &sz)) = (*self.idx).large.range(..=a).next_back() {
                if a + n * 8 <= s + sz {
                    self.ranges.push((a, n | 1 << RANGE_STRIDE_SHIFT));
                    self.work += 16;
                    return;
                }
            }
        }
        self.work += n;
        if self.young && n >= 64 && self.verify.is_none() {
            // A slice inside an old large object (an Array's buffer): young
            // references found here are remembered by card (slot), not by
            // re-remembering the traced owner, which would retrace the whole
            // array in every young pause.
            let a = p as usize;
            if let Some((&s, &sz)) = (*self.idx).large.range(..=a).next_back() {
                let l = s as *mut Header;
                if a + n * 8 <= s + sz && (*l).flags & (GC_MARK | GC_AGING) == GC_MARK {
                    self.visit_slice_carded(l, p, n, 1, 1);
                    return;
                }
            }
        }
        self.visit_slots(p, n);
    }
    /// `n` records of `stride` (>= 2) words starting at `p` whose first two
    /// words are precise Value slots (Hash entries: key, val, hash, next).
    /// Same budget, range-splitting and card handling as `visit_slice`.
    pub unsafe fn visit_pairs(&mut self, p: *mut Value, n: usize, stride: usize) {
        let words = n * stride;
        let a = p as usize;
        if self.young && words >= 64 && self.verify.is_none() {
            if let Some((&s, &sz)) = (*self.idx).large.range(..=a).next_back() {
                let l = s as *mut Header;
                if a + words * 8 <= s + sz && (*l).flags & (GC_MARK | GC_AGING) == GC_MARK && !self.new_large.contains(&s) {
                    // Old before this collection: every store of a heap
                    // value into its records dirtied a card (Hash entries:
                    // `entry_barrier`, `remember_slots`), and dirty cards
                    // are scanned from the remembered set. Retracing the
                    // owner (remembered for another field) must not scan
                    // the whole table again.
                    self.work += 16;
                    return;
                }
            }
        }
        if self.split && words > 2048 {
            if let Some((&s, &sz)) = (*self.idx).large.range(..=a).next_back() {
                if a + words * 8 <= s + sz {
                    // scan_range marks exact object starts only, so the
                    // non-Value words of the records are harmless
                    self.ranges.push((a, words | stride << RANGE_STRIDE_SHIFT));
                    self.work += 16;
                    return;
                }
            }
        }
        self.work += 2 * n;
        if self.young && words >= 64 && self.verify.is_none() {
            if let Some((&s, &sz)) = (*self.idx).large.range(..=a).next_back() {
                let l = s as *mut Header;
                if a + words * 8 <= s + sz && (*l).flags & (GC_MARK | GC_AGING) == GC_MARK {
                    self.visit_slice_carded(l, p, n, stride, 2);
                    return;
                }
            }
        }
        for i in 0..n {
            self.visit_slot(&mut *p.add(i * stride));
            self.visit_slot(&mut *p.add(i * stride + 1));
        }
    }
    unsafe fn visit_slice_carded(&mut self, l: *mut Header, p: *const Value, n: usize, stride: usize, per: usize) {
        use crate::heap::{cards_of, CARD_SHIFT};
        let cards = cards_of(l as usize);
        let mut dirty = false;
        for r in 0..n {
            for j in 0..per {
            let sp = p.add(r * stride + j);
            let v = *sp;
            if v.is_heap() {
                if (cfg!(debug_assertions) || CHECK.load(Ordering::Relaxed)) && (*self.idx).find(v.0 as usize, false).is_none() {
                    self.cur = l;
                    self.bad_ref(v);
                }
                let q = v.as_ptr();
                self.mark(q);
                if (*q).flags & GC_AGING != 0 {
                    *cards.add((sp as usize - l as usize) >> CARD_SHIFT) = self.card_tag;
                    dirty = true;
                }
            }
            }
        }
        if dirty && (*l).flags & GC_CREM == 0 {
            self.push_card_rem(l as usize);
        }
    }
    /// Remember large object `o` for its dirty cards after this collection.
    unsafe fn push_card_rem(&mut self, o: usize) {
        let e = (o | 1) as *mut Header;
        if !self.defer_rem {
            (*(o as *mut Header)).flags |= GC_CREM;
            self.rem.push(e);
        } else if self.rem.last() != Some(&e) {
            self.rem.push(e);
        }
    }
    /// A word that may or may not be a reference (stack slot, C struct field):
    /// keeps the object it points into alive and pins it.
    pub fn visit_conservative(&mut self, word: u64) {
        if word < 4096 {
            return;
        }
        unsafe {
            if let Some(p) = (*self.idx).find(word as usize, true) {
                if self.verify.is_some() {
                    if is_fwd(p) {
                        // a conservative root refers to a moved object
                        self.fwd_refs.push((p as usize, 1));
                        return;
                    }
                } else if (*p).flags & GC_PINNED == 0 {
                    (*p).flags |= GC_PINNED;
                    self.pinned.push(p);
                }
                self.mark(p);
            }
        }
    }
    #[inline(always)]
    unsafe fn mark(&mut self, p: *mut Header) {
        if let Some(set) = &mut self.verify {
            if set.insert(p as usize) {
                if (*p).flags & GC_MARK == 0 && (*p).flags & GC_AGING == 0 {
                    self.missing.push((p as usize, self.cur as usize));
                }
                self.stack.push(p);
            }
            return;
        }
        let f = (*p).flags;
        if f & GC_MARK == 0 {
            if self.evac && f & GC_LARGE == 0 && *evac_flag(block_of(p as usize)) != 0 {
                // candidate: marked in the bitmap only, so that the write
                // barrier keeps treating it as white (stores of it into
                // black objects are retraced, and record their slot)
                let (b, g) = (block_of(p as usize), granule(p as usize));
                if !bm_get(b, OFF_MARK_BM, g) {
                    bm_set(b, OFF_MARK_BM, g);
                    self.stack.push(p);
                }
                return;
            }
            // past AGING_CAP first-time survivors in one collection, promote
            // (a structure being built: its end-of-collection unmarking would
            // be one long step, and it would be marked again next time)
            let age = if self.young && !self.tenure && f & GC_AGED == 0 && self.aging.len() < AGING_CAP_N.load(Ordering::Relaxed) {
                self.aging.push(p);
                GC_AGED | GC_AGING
            } else {
                0
            };
            (*p).flags = f | GC_MARK | age;
            if f & GC_LARGE == 0 {
                bm_set(block_of(p as usize), OFF_MARK_BM, granule(p as usize));
            } else if self.young {
                self.new_large.insert(p as usize);
            }
            self.stack.push(p);
        }
    }
    /// Trace grey objects until the stack is empty (true) or the budget is
    /// exhausted (false).
    unsafe fn drain(&mut self, b: &mut Budget, marked: &mut u64) -> bool {
        loop {
            while let Some(p) = self.stack.pop() {
                *marked += 1;
                self.cur = p;
                trace_obj(p, self);
                let w = core::mem::take(&mut self.work);
                if b.spend(1 + w / 8) {
                    self.cur = core::ptr::null_mut();
                    return self.stack.is_empty() && self.ranges.is_empty();
                }
            }
            self.cur = core::ptr::null_mut();
            if self.ranges.is_empty() {
                return true;
            }
            if !self.scan_range(b) {
                return false;
            }
        }
    }
    /// Scan queued big ranges (incremental marking) in 1024-slot chunks.
    /// Every word is checked to be an exact object start before it is
    /// marked: the mutator may have reused part of the range meanwhile, but
    /// the memory stays allocated (it lies in a large object, and nothing is
    /// freed while marking runs). Returns false when the budget ran out.
    unsafe fn scan_range(&mut self, b: &mut Budget) -> bool {
        while self.stack.is_empty() {
            let Some((p, nw)) = self.ranges.pop() else { return true };
            let (n, stride) = (nw & RANGE_WORDS, nw >> RANGE_STRIDE_SHIFT);
            // chunks keep record alignment
            let k = n.min(if stride > 1 { 1024 - 1024 % stride } else { 1024 });
            if n > k {
                self.ranges.push((p + k * 8, (n - k) | stride << RANGE_STRIDE_SHIFT));
            }
            // young collection: a range in a large object that stays old
            // remembers its aging references by card (as `visit_slice_carded`)
            let mut holder = 0usize;
            if self.young {
                if let Some((&s, _)) = (*self.idx).large.range(..=p).next_back() {
                    if (*(s as *mut Header)).flags & (GC_MARK | GC_AGING) == GC_MARK {
                        holder = s;
                    }
                }
            }
            let mut dirty = false;
            for i in 0..k {
                let w = core::ptr::read_volatile((p as *const u64).add(i));
                if Value(w).is_heap() && (*self.idx).find(w as usize, false).is_some() {
                    let q = w as *mut Header;
                    if self.evac && in_cand(q) {
                        // a Value slot of a precise range is recorded; any
                        // other word (cards, hash/next words) pins
                        if stride == 1 || (stride > 1 && i % stride < 2) {
                            self.slots.push((p + i * 8, 0));
                        } else {
                            self.pin(q);
                        }
                    }
                    self.mark(q);
                    if holder != 0 && (*q).flags & GC_AGING != 0 {
                        let sp = p + i * 8;
                        *crate::heap::cards_of(holder).add((sp - holder) >> crate::heap::CARD_SHIFT) = self.card_tag;
                        dirty = true;
                    }
                }
            }
            if dirty && (*(holder as *mut Header)).flags & GC_CREM == 0 {
                self.push_card_rem(holder);
            }
            if b.spend(1 + k / 8) {
                return self.stack.is_empty() && self.ranges.is_empty();
            }
        }
        true
    }
}

/// Process one remembered-set entry: retrace a remembered object, or (tag
/// bit 0 set) scan only the dirty cards of a large object.
unsafe fn rescan_entry(v: &mut Visitor, e: usize) {
    PAUSE_REMSET.fetch_add(1, Ordering::Relaxed);
    if TRACE_NS.load(Ordering::Relaxed) != 0 {
        let t = Instant::now();
        rescan_entry_inner(v, e);
        let ns = t.elapsed().as_nanos() as u64;
        if ns > TRACE_NS.load(Ordering::Relaxed) / 4 {
            let p = (e & !1) as *mut Header;
            let sz = (*v.idx).large.get(&(e & !1)).copied().unwrap_or(0);
            // first data word (a buffer pointer for Array/Hash): its holder's state
            let d = *((e & !1) as *const usize).add(3);
            let (dl, df) = match (d >= 24).then(|| (*v.idx).large.get(&(d - 24))).flatten() {
                Some(&s) => (s, (*((d - 24) as *const Header)).flags & 0xffff),
                None => (0, 0),
            };
            eprintln!("JDGC trace   remset entry {:#x} cards={} kind={} sub={:#x} large_size={} buf_large={} buf_gcflags={:#x} buf_new={} {:.3}ms", e & !1, e & 1, (*p).kind_bits(), (*p).flags >> jdruby_abi::FL_KIND_SHIFT & 0xff, sz, dl, df, v.new_large.contains(&(d.wrapping_sub(24))), ns as f64 / 1e6);
        }
        return;
    }
    rescan_entry_inner(v, e);
}
unsafe fn rescan_entry_inner(v: &mut Visitor, e: usize) {
    if e & 1 == 0 {
        let p = e as *mut Header;
        (*p).flags &= !GC_REM;
        v.cur = p;
        trace_obj(p, v);
        v.cur = core::ptr::null_mut();
    } else {
        scan_cards(v, e & !1);
    }
}

/// Scan the dirty cards of large object `o` (see `write_barrier_slot`).
/// Words are not known to be live slots (a card may cover stale elements
/// beyond an Array's length, or header words), so each is marked only if it
/// is the exact start of an object, as in `scan_range`. In a young pause a
/// card that still refers to an aging object stays dirty and the object is
/// remembered again.
unsafe fn scan_cards(v: &mut Visitor, o: usize) {
    use crate::heap::{cards_of, CARD_SHIFT};
    let p = o as *mut Header;
    let Some(&size) = (*v.idx).large.get(&o) else { return };
    (*p).flags &= !GC_CREM;
    let cards = cards_of(o);
    let n = (size + (1 << CARD_SHIFT) - 1) >> CARD_SHIFT;
    if !v.young && v.verify.is_none() {
        // full cycle: dirty cards become budgeted ranges (`scan_range`), so a
        // large object with many dirty cards does not lengthen one slice
        let mut c = 0;
        while c < n {
            if *cards.add(c) == 0 {
                c += 1;
                continue;
            }
            let c0 = c;
            while c < n && *cards.add(c) != 0 {
                *cards.add(c) = 0;
                c += 1;
            }
            let lo = o + (c0 << CARD_SHIFT);
            let hi = (o + (c << CARD_SHIFT)).min(o + size);
            v.ranges.push((lo, (hi - lo) / 8));
            v.work += 2;
        }
        return;
    }
    scan_cards_from(v, o, 0, &mut Budget::unlimited());
}

/// Young pause: scan the dirty cards of large object `o` from card `from`
/// on (`from` = 0: the start of its remembered-set entry). Returns the card
/// to resume at if the budget ran out (incremental young collections).
/// A card that still refers to an aging object gets the collection's card
/// tag (`Visitor::card_tag`, alternating 2/3) instead of staying 1: it is
/// dirty for the next collection, but a later visit of the same object in
/// this collection skips it (its references are marked), so a big buffer
/// full of young references is scanned once per collection, not once per
/// pause. The barrier writes 1, so a store after the scan makes it dirty
/// again. Full cycles treat every nonzero card as dirty.
unsafe fn scan_cards_from(v: &mut Visitor, o: usize, from: usize, b: &mut Budget) -> Option<usize> {
    use crate::heap::{cards_of, CARD_SHIFT};
    let p = o as *mut Header;
    let Some(&size) = (*v.idx).large.get(&o) else { return None };
    if from == 0 {
        (*p).flags &= !GC_CREM;
    }
    let cards = cards_of(o);
    let n = (size + (1 << CARD_SHIFT) - 1) >> CARD_SHIFT;
    let tag = v.card_tag;
    let mut c = from;
    while c < n {
        if c + 8 <= n && core::ptr::read_unaligned(cards.add(c) as *const u64) == 0 {
            c += 8;
            continue;
        }
        let cv = *cards.add(c);
        if cv == 0 || (v.young && cv == tag) {
            c += 1;
            continue;
        }
        *cards.add(c) = 0;
        let tc = if TRACE_NS.load(Ordering::Relaxed) != 0 { Some(Instant::now()) } else { None };
        let lo = o + (c << CARD_SHIFT);
        let hi = (lo + (1 << CARD_SHIFT)).min(o + size);
        let mut young_ref = false;
        let mut refs = 0usize;
        let mut a = lo;
        while a < hi {
            let w = core::ptr::read_volatile(a as *const u64);
            if Value(w).is_heap() && w as usize != o && (*v.idx).find(w as usize, false).is_some() {
                let q = w as *mut Header;
                v.mark(q);
                refs += 1;
                young_ref |= v.young && (*q).flags & GC_AGING != 0;
            }
            a += 8;
        }
        let w = (hi - lo) / 8;
        if young_ref {
            *cards.add(c) = tag;
            v.push_card_rem(o);
        }
        c += 1;
        // Every reference costs an index lookup and a header touch (a cache
        // miss each): a card full of references is ~64 misses. Charging only
        // the words checked the clock every ~28 cards, which let one entry
        // overshoot a 50 us deadline by 0.3-0.9 ms (string_build young
        // pauses, remset=0.93). References are charged 4 units each.
        CARD_SCANNED.fetch_add(1 | (refs << 32), Ordering::Relaxed);
        #[cfg(test)]
        CARD_STACK_MAX.fetch_max(v.stack.len(), Ordering::Relaxed);
        if let Some(t) = tc {
            let ns = t.elapsed().as_nanos() as u64;
            if ns > 20_000 {
                eprintln!("JDGC trace     slow card {c} refs={refs} {:.3}ms", ns as f64 / 1e6);
            }
        }
        if b.spend(1 + w / 8 + 4 * refs) && c < n {
            return Some(c);
        }
        // Drain the grey objects found so far: a long run of dirty cards
        // (800k Strings in one buffer) otherwise pushes them all first, and
        // the mark stack's doubling reallocations (a 1-2 MB copy plus ~257
        // first-touch faults) landed inside one pause: 0.3-0.45 ms single
        // cards in string_build young pauses.
        if v.stack.len() >= card_drain() && v.verify.is_none() {
            let mut m = 0;
            let ok = v.drain(b, &mut m);
            v.marked_extra += m;
            if !ok && c < n {
                return Some(c);
            }
        }
    }
    None
}
/// Mark-stack depth at which `scan_cards_from` traces what it found
/// (`JDRUBY_GC_CARD_DRAIN`, 0 = never; default 1024).
fn card_drain() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| match std::env::var("JDRUBY_GC_CARD_DRAIN").ok().and_then(|s| s.parse::<usize>().ok()) {
        Some(0) => usize::MAX,
        Some(n) => n,
        None => 1024,
    })
}
/// Trace diagnostics: cards scanned (low 32 bits) and references found
/// (high bits) by `scan_cards_from`.
static CARD_SCANNED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Tests: deepest mark stack seen after a card of `scan_cards_from`.
#[cfg(test)]
pub(crate) static CARD_STACK_MAX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[inline]
unsafe fn trace_obj(p: *mut Header, v: &mut Visitor) {
    let k = (*p).kind_bits() as usize;
    let t = TRACE[k].load(Ordering::Acquire);
    if t != 0 {
        let f: TraceFn = core::mem::transmute(t);
        f(p, v);
    }
}

unsafe fn finalize(p: *mut Header) -> bool {
    let f = (*p).flags;
    let mut any = false;
    if f & jdruby_abi::FL_FINALIZE != 0 {
        let h = FIN_HOOK.load(Ordering::Acquire);
        if h != 0 {
            let h: FinalizeFn = core::mem::transmute(h);
            h(p);
            any = true;
        }
    }
    let k = FINALIZE[(f & 0xff) as usize].load(Ordering::Acquire);
    if k != 0 {
        let k: FinalizeFn = core::mem::transmute(k);
        k(p);
        any = true;
    }
    any
}

/// Bytes of the collecting thread's stack above its pause-time `sp` that are
/// copied at pause start (covers the GC's own frames between the pause entry
/// and `capture`).
const SNAP_BYTES: usize = 64 << 10;
/// (collecting thread's record, end of the copied range, copied words).
static SELF_SNAP: Mutex<(usize, usize, Vec<u64>)> = Mutex::new((0, 0, Vec::new()));

/// The collecting thread keeps running GC code on its own stack during the
/// pause: frames in `[sp, gc entry)` are reused by marking (e.g. locals of
/// `Index::find` holding the start of a dead large object), so scanning that
/// memory live makes later scans (verifier, full-cycle termination) see words
/// the first scan did not. Every scan of this thread reads the pause-start
/// copy of that window instead, so all scans see the same roots.
#[inline(never)]
unsafe fn snapshot_own_stack(me: *mut ThreadRec, sp: usize) {
    let base = (*me).stack_base & !7;
    let lo = sp & !7;
    let hi = (lo + SNAP_BYTES).min(base).max(lo);
    let mut g = lock(&SELF_SNAP);
    g.2.clear();
    let mut a = lo;
    while a < hi {
        g.2.push(core::ptr::read_volatile(a as *const u64));
        a += 8;
    }
    g.0 = me as usize;
    g.1 = hi;
}

/// Tests: objects `scan_thread` finds for `r` (verifier mode), with the
/// stack snapshot of `snap` (taken at its current `sp`) or none.
#[cfg(test)]
pub(crate) unsafe fn test_scan_thread(r: *mut ThreadRec, snap: Option<()>, mutate: impl FnOnce()) -> HashSet<usize> {
    if snap.is_some() {
        snapshot_own_stack(r, (*r).sp);
    } else {
        lock(&SELF_SNAP).0 = 0;
    }
    mutate();
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*idx, false, Vec::new());
    v.verify = Some(HashSet::new());
    scan_thread(r, &mut v);
    lock(&SELF_SNAP).0 = 0;
    v.verify.take().unwrap()
}

unsafe fn scan_thread(r: *mut ThreadRec, v: &mut Visitor) {
    let base = (*r).stack_base & !7;
    let mut a = (*r).sp & !7;
    {
        let g = lock(&SELF_SNAP);
        if g.0 == r as usize {
            for &w in g.2.iter() {
                v.visit_conservative(w);
            }
            a = g.1;
        }
    }
    while a < base {
        v.visit_conservative(core::ptr::read_volatile(a as *const u64));
        a += 8;
    }
    for &w in (*r).regs.iter() {
        v.visit_conservative(w);
    }
    let th = (*r).th;
    if !th.is_null() {
        v.visit_conservative((*th).pending.0);
        let mut f = (*th).frame;
        let mut n = 0;
        while !f.is_null() && n < (1 << 20) {
            for w in [(*f).self_, (*f).data, (*f).blk, (*f).env, (*f).specials] {
                v.visit_conservative(w.0);
            }
            f = (*f).prev;
            n += 1;
        }
    }
}

unsafe fn for_each_start(b: usize, mut f: impl FnMut(usize)) {
    for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
        let mut w = *((b + OFF_START_BM + wi * 8) as *const u64);
        while w != 0 {
            let g = wi * 64 + w.trailing_zeros() as usize;
            w &= w - 1;
            f(g);
        }
    }
}

/// Drop the marks of one block (full cycle, clearing phase). Line marks stay:
/// the allocator uses them until the sweep recomputes them.
///
/// Only objects with a mark bitmap bit are visited: every block object
/// whose header carries `GC_MARK` got its bitmap bit in the same step
/// (`Visitor::mark`, evacuation), the sweep keeps the bits of old objects,
/// and `GC_REM` is only ever set on `GC_MARK` objects. Young and dead
/// objects' headers are not touched (a full-heap header walk was most of the
/// clearing time). The verifier checks the invariant on every start.
unsafe fn clear_block(b: usize, verify: bool) {
    const CLR: u64 = !(GC_MARK | GC_REM);
    if verify {
        for_each_start(b, |g| {
            let p = (b + g * GRANULE) as *mut Header;
            if (*p).flags & (GC_MARK | GC_REM) != 0 && !bm_get(b, OFF_MARK_BM, g) {
                eprintln!("JDGC verify: {:#x} flags={:#x} has GC_MARK/GC_REM without its mark bit", p as usize, (*p).flags);
                std::process::abort();
            }
        });
    }
    // only nonzero bitmap words are written (a block without old objects is
    // read, not dirtied)
    for wi in 0..(BLOCK_SIZE / GRANULE / 64) {
        let wp = (b + OFF_MARK_BM + wi * 8) as *mut u64;
        let mut w = *wp;
        if w == 0 {
            continue;
        }
        *wp = 0;
        while w != 0 {
            let g = wi * 64 + w.trailing_zeros() as usize;
            w &= w - 1;
            let p = (b + g * GRANULE) as *mut Header;
            (*p).flags &= CLR;
        }
    }
}

/// Returns (free lines, freed objects, finalized objects, young survivors).
///
/// Works on the start and mark bitmaps 64 granules at a time: dead objects
/// (start without mark) are counted and dropped word-wise without reading
/// their headers, unless the block may hold finalizable objects
/// (`fin_flag`). Survivors whose header has no `GC_MARK` aged in the last
/// young collection: their mark bitmap bit is cleared so they stay young.
/// Runs with the world running: it writes only this block's bitmaps and
/// metadata (no mutator touches a block that is pending sweep) and reads
/// survivor headers.
unsafe fn sweep_block(b: usize, hdr: bool) -> (usize, u64, u64, bool) {
    let lm = line_marks(b);
    // recomputed from the live objects below (old ones keep their mark bits)
    core::ptr::write_bytes(lm.add(META_LINES), 0, USABLE_LINES);
    let (mut freed, mut fin) = (0u64, 0u64);
    let has_fin = *fin_flag(b) != 0;
    let mut any_live = false;
    let mut young_live = false;
    let mut live_g = 0usize;
    for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
        let sp = (b + OFF_START_BM + wi * 8) as *mut u64;
        let s = *sp;
        if s == 0 {
            continue;
        }
        let mp = (b + OFF_MARK_BM + wi * 8) as *mut u64;
        let m = *mp;
        let dead = s & !m;
        if dead != 0 {
            freed += dead.count_ones() as u64;
            if has_fin {
                let mut w = dead;
                while w != 0 {
                    let g = wi * 64 + w.trailing_zeros() as usize;
                    w &= w - 1;
                    if finalize((b + g * GRANULE) as *mut Header) {
                        fin += 1;
                    }
                }
            }
            // The dead objects' end bits may stay: each lies before any later
            // start, so it never shadows a live object's end (see block.rs).
            *sp = s & m;
        }
        let mut live = s & m;
        any_live |= live != 0;
        while live != 0 {
            let g = wi * 64 + live.trailing_zeros() as usize;
            live &= live - 1;
            let p = (b + g * GRANULE) as *mut Header;
            if hdr && core::ptr::read_volatile(&(*p).flags) & GC_MARK == 0 {
                // aged young survivor
                *mp &= !(1u64 << (g & 63));
                young_live = true;
            }
            let e = find_end(b, g);
            live_g += e + 1 - g;
            for l in (g * GRANULE / LINE_SIZE)..=(e * GRANULE / LINE_SIZE) {
                *lm.add(l) = 1;
            }
        }
    }
    if !any_live {
        *fin_flag(b) = 0;
    }
    *live_bytes(b) = (live_g * GRANULE) as u32;
    let mut free = 0;
    for l in META_LINES..LINES {
        if *lm.add(l) == 0 {
            free += 1;
        }
    }
    (free, freed, fin, young_live)
}

/// Sweep one pending block and put it on the right list.
unsafe fn sweep_one(h: &mut Heap, b: usize) {
    let old_fl = *free_lines(b) as isize;
    let (fl, fr, fi, young_live) = sweep_block(b, h.sweep_full || h.sweep_aged);
    *free_lines(b) = fl as u32;
    h.used_lines += old_fl - fl as isize;
    *young(b) = 0;
    if young_live {
        *young(b) = 1;
        h.young_blocks.push(b);
    }
    h.stats.freed_objects += fr;
    h.stats.finalized_objects += fi;
    h.sweep_live_lines += USABLE_LINES - fl;
    if fl == USABLE_LINES {
        *list_state(b) = LS_FREE;
        h.free.push(b);
    } else if fl > 0 {
        *list_state(b) = LS_RECYCLABLE;
        h.recyclable.push(b);
    } else {
        *list_state(b) = LS_NONE;
    }
}

/// Lazy sweep of large objects after a full cycle (no aging there).
unsafe fn sweep_large_one(h: &mut Heap, p: usize) {
    let o = p as *mut Header;
    if (*o).flags & GC_MARK == 0 {
        if finalize(o) {
            h.stats.finalized_objects += 1;
        }
        h.stats.freed_objects += 1;
        let mut idx = INDEX.write().unwrap_or_else(|e| e.into_inner());
        let sz = idx.large.remove(&p).unwrap_or(0);
        drop(idx);
        h.large_bytes -= sz;
        free_large(p, sz);
    }
}

/// Sweep pending blocks until `budget` is exhausted (or all are done).
/// Returns true when nothing is pending any more.
pub unsafe fn sweep_some(h: &mut Heap, budget: &mut Budget) -> bool {
    let t = Instant::now();
    while let Some(p) = h.sweep_large.pop() {
        sweep_large_one(h, p);
        if budget.spend(4) {
            break;
        }
    }
    while let Some(b) = h.sweep.pop() {
        sweep_one(h, b);
        if budget.spend(64) {
            break;
        }
    }
    h.stats.phase_ns[PH_LAZY_SWEEP] += t.elapsed().as_nanos() as u64;
    let done = h.sweep.is_empty() && h.sweep_large.is_empty();
    if done {
        sweep_done(h);
    }
    done
}

/// **Background sweeping** (`JDRUBY_GC_THREADS=n`, n helper threads; see
/// `start_sweepers`). The lazy sweep of a collection is mostly done by
/// helper threads instead of the allocating mutator: a helper takes the heap
/// lock, sweeps a short batch of pending blocks (`sweep_one`, exactly what
/// the allocator would do) and releases it. Everything a sweep touches is
/// either guarded by the heap lock (lists, counters, `list_state`) or is
/// block metadata no mutator writes while the block is pending (a pending
/// block is in no allocator list and no TLAB; its start/mark bitmaps and
/// line marks change only in sweeps); live headers are only read (`GC_MARK`
/// changes only inside pauses, which hold the heap lock). Blocks that may
/// hold objects with finalizers (`fin_flag`) and large objects are left to
/// the mutator: finalizers run runtime code (object-id tables, C `dfree`)
/// that is not thread-safe. Collections hold the heap lock for their whole
/// pause, so a helper never runs during one.
pub static SWEEPERS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static SWEEP_GEN: Mutex<u64> = Mutex::new(0);
static SWEEP_CV: std::sync::Condvar = std::sync::Condvar::new();

/// Start `n` background sweepers (once per process; later calls only
/// change nothing). `n` = 0: the allocator sweeps alone.
pub fn start_sweepers(n: usize) {
    if n == 0 || SWEEPERS.compare_exchange(0, n, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return;
    }
    for i in 0..n {
        let _ = std::thread::Builder::new().name(format!("jdgc-sweep-{i}")).spawn(sweeper_loop);
    }
}

/// A collection set up a sweep list: wake the helpers.
pub(crate) fn wake_sweepers() {
    if SWEEPERS.load(Ordering::Relaxed) != 0 {
        *lock(&SWEEP_GEN) += 1;
        SWEEP_CV.notify_all();
    }
}

fn sweeper_loop() {
    let mut seen = 0u64;
    loop {
        {
            let mut g = lock(&SWEEP_GEN);
            while *g == seen {
                g = SWEEP_CV.wait(g).unwrap_or_else(|e| e.into_inner());
            }
            seen = *g;
        }
        loop {
            let n = {
                let mut h = lock(&crate::heap::HEAP);
                unsafe { sweep_batch_bg(&mut h) }
            };
            if n == 0 {
                break;
            }
            // let a waiting mutator take the lock
            std::thread::yield_now();
        }
    }
}

/// One helper batch (heap lock held): up to 16 pending blocks without
/// finalizable objects. Returns the number swept.
pub(crate) unsafe fn sweep_batch_bg(h: &mut Heap) -> usize {
    let t = Instant::now();
    let mut n = 0;
    let mut i = h.sweep.len();
    let mut looked = 0;
    while i > 0 && n < 16 && looked < 64 {
        i -= 1;
        looked += 1;
        let b = h.sweep[i];
        if *fin_flag(b) != 0 {
            continue;
        }
        h.sweep.swap_remove(i);
        sweep_one(h, b);
        n += 1;
    }
    h.stats.phase_ns[PH_BG_SWEEP] += t.elapsed().as_nanos() as u64;
    if n != 0 && h.sweep.is_empty() && h.sweep_large.is_empty() {
        sweep_done(h);
    }
    n
}

/// Sweep one pending block taken by the allocator (`acquire_block`).
pub unsafe fn sweep_block_now(h: &mut Heap, b: usize) {
    let t = Instant::now();
    sweep_one(h, b);
    h.stats.phase_ns[PH_LAZY_SWEEP] += t.elapsed().as_nanos() as u64;
    if h.sweep.is_empty() && h.sweep_large.is_empty() {
        sweep_done(h);
    }
}

/// Every pending block is swept: pacing after a full cycle, page release.
unsafe fn sweep_done(h: &mut Heap) {
    if h.sweep_full {
        sweep_done_full(h);
    }
    if h.trim_pending {
        h.trim_pending = false;
        let t = Instant::now();
        trim_free(h);
        h.stats.phase_ns[PH_LAZY_SWEEP] += t.elapsed().as_nanos() as u64;
    }
}

pub unsafe fn finish_sweep(h: &mut Heap) {
    if !h.sweep.is_empty() || !h.sweep_large.is_empty() {
        sweep_some(h, &mut Budget::unlimited());
    }
}

/// End of the lazy sweep that follows a full cycle: pacing for the next one.
///
/// Pacing: the heap goal is `live x growth` (live + external bytes found by
/// this cycle, at least `initial_heap`, the small fixed floor). `growth`
/// is a controller on GC cost: if the full-cycle pauses since the previous
/// cycle took more than `gc_cpu_pct`% of the wall time, the goal grows by a
/// quarter (fewer cycles); below half of that it shrinks by a fifth (less
/// memory), within `[min_growth_pct, max_growth_pct]`. Young pauses start
/// the next cycle at `full_trigger`: the goal minus the bytes allocated
/// during this cycle (at most half the headroom), so the heap peaks near
/// the goal instead of goal + what the mutator allocates while marking.
const SMALL_LIVE: usize = 256 << 20;
const SMALL_GROWTH_PCT: usize = 400;
// goal floor live + this for small heaps (0: off; a fixed floor inflates the
// RSS of tiny scripts that allocate a lot, see bench/gc/small.sh)
const SMALL_HEADROOM: usize = 0;

/// Small-heap goal floor: (growth %, absolute headroom bytes).
/// `JDRUBY_GC_SMALL_GROWTH=<pct>` and `JDRUBY_GC_SMALL_HEADROOM_MB=<mb>`
/// override the defaults (for the sizing sweeps in bench/gc/README.md).
fn small_policy() -> (usize, usize) {
    static P: std::sync::OnceLock<(usize, usize)> = std::sync::OnceLock::new();
    *P.get_or_init(|| {
        let g = std::env::var("JDRUBY_GC_SMALL_GROWTH").ok().and_then(|s| s.parse().ok()).unwrap_or(SMALL_GROWTH_PCT);
        let m = std::env::var("JDRUBY_GC_SMALL_HEADROOM_MB").ok().and_then(|s| s.parse::<usize>().ok()).map_or(SMALL_HEADROOM, |m| m << 20);
        (g, m)
    })
}

unsafe fn sweep_done_full(h: &mut Heap) {
    h.sweep_full = false;
    let live = h.sweep_live_lines * LINE_SIZE + h.large_bytes;
    let ext = EXTERNAL.load(Ordering::Relaxed);
    let total = live + ext.max(0) as usize;
    h.stats.live_bytes = live as u64;
    // old-space garbage this cycle found: promoted objects that died
    // (young survivors of the last young collection count as old here)
    h.promoted_garbage.push(h.old_at_cycle.saturating_sub(live));
    let now = Instant::now();
    if let Some(t) = h.pacer_last {
        let span = now.duration_since(t).as_nanos().max(1) as u64;
        let pct = h.full_gc_ns.saturating_mul(100) / span;
        let target = h.cfg.gc_cpu_pct as u64;
        if pct > target {
            h.growth_pct = h.growth_pct * 5 / 4;
        } else if pct * 2 < target {
            h.growth_pct = h.growth_pct * 4 / 5;
        }
    }
    h.growth_pct = h.growth_pct.clamp(h.cfg.min_growth_pct.max(110), h.cfg.max_growth_pct.max(h.cfg.min_growth_pct).max(110));
    h.stats.growth_pct = h.growth_pct as u64;
    h.pacer_last = Some(now);
    h.full_gc_ns = 0;
    // Small heaps (live < SMALL_LIVE) must not trade wall time for memory:
    // the goal is at least live x SMALL_GROWTH_PCT and live + SMALL_HEADROOM
    // there (absolute memory is small anyway); the controller above governs
    // big heaps. An explicit JDRUBY_GC_OLD_GROWTH (min == max) is honoured.
    let mut goal = total / 100 * h.growth_pct;
    if total < SMALL_LIVE && h.cfg.min_growth_pct != h.cfg.max_growth_pct {
        let (pct, headroom) = small_policy();
        goal = goal.max(total / 100 * pct).max(total + headroom);
    }
    h.full_threshold = h.cfg.initial_heap.max(goal);
    let headroom = h.full_threshold.saturating_sub(total);
    h.full_trigger = h.full_threshold - h.cycle_alloc.min(headroom / 2);
    h.need_full = false;
}

/// Free blocks kept resident after a sweep: one young space (the next
/// allocation burst) plus whatever keeps the block heap at the pacer's heap
/// goal (+10%): memory the heap will grow back into before the next full
/// cycle is not returned (that would only page-fault it in again), the
/// excess beyond the goal (left by a cycle's allocation, or by a goal that
/// shrank) is. `JDRUBY_GC_RETAIN_KB` overrides it (0 = release every free
/// block that stayed free).
fn retain_blocks(h: &Heap, free: usize) -> usize {
    if let Some(kb) = RETAIN_KB.get().copied().flatten() {
        return kb / (BLOCK_SIZE >> 10);
    }
    let used = h.blocks.len().saturating_sub(free);
    let goal = h.full_threshold.saturating_sub(h.large_bytes) / BLOCK_SIZE * 11 / 10;
    h.young_limit / BLOCK_SIZE + 2 + goal.saturating_sub(used)
}
static RETAIN_KB: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();

/// End of a sweep (young or full): return the pages of free blocks beyond
/// `retain_blocks` to the OS. `free` is a stack (allocation pops the most
/// recently freed block, whose pages are hot), so the blocks deep in it are
/// the cold ones. Hysteresis: a block is released only if it was already
/// free at the previous trim (`released_flag`: 0 = in use since, 1 = free at
/// the last trim, 2 = released), so a burst that frees and reuses blocks
/// between two collections does not page-fault them in and out. Stale list
/// entries are dropped on the way.
unsafe fn trim_free(h: &mut Heap) {
    RETAIN_KB.get_or_init(|| std::env::var("JDRUBY_GC_RETAIN_KB").ok().and_then(|s| s.parse().ok()));
    let mut list = core::mem::take(&mut h.free);
    list.retain(|&b| *list_state(b) == LS_FREE);
    let keep = retain_blocks(h, list.len());
    let n = list.len();
    for (i, &b) in list.iter().enumerate() {
        if n - i <= keep {
            break;
        }
        match *released_flag(b) {
            0 | RF_FRESH => *released_flag(b) = 1,
            1 => {
                if crate::heap::release_block(b) {
                    *released_flag(b) = 2;
                    h.stats.released_blocks += 1;
                }
            }
            _ => {}
        }
    }
    h.free = list;
}

// ---- pauses -----------------------------------------------------------------

struct Pause {
    t0: Instant,
    tg: MutexGuard<'static, Threads>,
    kind: u8,
    ph0: [u64; NPHASES],
    ru0: (i64, i64),
    cpu0: u64,
    stop_ns: u64,
}

/// CPU time of the calling thread (ns): pauses are also logged in CPU time,
/// which leaves out time the OS had the collecting thread descheduled.
pub fn thread_cpu_ns() -> u64 {
    #[cfg(target_os = "linux")]
    unsafe {
        extern "C" {
            fn clock_gettime(clk: i32, ts: *mut [i64; 2]) -> i32;
        }
        let mut ts = [0i64; 2];
        if clock_gettime(3, &mut ts) == 0 {
            return ts[0] as u64 * 1_000_000_000 + ts[1] as u64;
        }
    }
    0
}

/// (minor faults, involuntary context switches) of the calling thread.
fn rusage_thread() -> (i64, i64) {
    #[cfg(target_os = "linux")]
    unsafe {
        extern "C" {
            fn getrusage(who: i32, r: *mut [i64; 18]) -> i32;
        }
        let mut r = [0i64; 18];
        if getrusage(1, &mut r) == 0 {
            return (r[8], r[17]);
        }
    }
    (0, 0)
}

/// `JDRUBY_GC_TRACE_US`: pauses longer than this are printed with their
/// phase breakdown (0 = off).
pub static TRACE_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// `JDRUBY_GC_PAUSE_LIMIT_US`: every pause longer than this is logged as
/// `JDGC PAUSE_LIMIT ...` with its phase breakdown and counted (stats line
/// `pause_limit over=<cpu-bound> over_descheduled=<wall only>`), so
/// `bench/gc/handback.sh` catches regressions (0 = off).
pub static PAUSE_LIMIT_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static PAUSE_OVER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static PAUSE_OVER_DESCHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// `JDRUBY_GC_CHECK`: validate every precise reference (see `Visitor::bad_ref`).
pub static CHECK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Diagnostics: the embedder's name for a class word (`set_describe_hook`).
pub static DESCRIBE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
unsafe fn describe_class(w: u64) -> String {
    let f = DESCRIBE.load(Ordering::Relaxed);
    let idx = INDEX.try_read();
    let ok = w & 7 == 0 && w > 4096 && idx.as_ref().map_or(false, |i| i.find(w as usize, false).is_some());
    drop(idx);
    if f == 0 || !ok {
        return format!("{w:#x}");
    }
    core::mem::transmute::<usize, fn(u64) -> String>(f)(w)
}
/// Remembered-set entries processed by the current pause (trace output).
static PAUSE_REMSET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe fn pause_begin(h: &mut Heap, kind: u8) -> Pause {
    let t0 = Instant::now();
    let me = current();
    let mut regs = [0u64; NREGS];
    let sp = capture(&mut regs);
    if !me.is_null() {
        (*me).sp = sp;
        (*me).regs = regs;
        snapshot_own_stack(me, sp);
    }
    let tg = stop_world(me);
    for &r in tg.list.iter() {
        crate::heap::close_tlab(&mut (*r).tlab);
    }
    h.stats.phase_ns[PH_STOP] += t0.elapsed().as_nanos() as u64;
    h.stats.total_stop_ns += t0.elapsed().as_nanos() as u64;
    PAUSE_REMSET.store(0, Ordering::Relaxed);
    let trace = TRACE_NS.load(Ordering::Relaxed) != 0 || PAUSE_LIMIT_NS.load(Ordering::Relaxed) != 0;
    let ru0 = if trace { rusage_thread() } else { (0, 0) };
    Pause { t0, tg, kind, ph0: h.stats.phase_ns, ru0, cpu0: thread_cpu_ns(), stop_ns: t0.elapsed().as_nanos() as u64 }
}

unsafe fn pause_end(h: &mut Heap, p: Pause) {
    lock(&SELF_SNAP).0 = 0;
    resume_world(p.tg);
    let pause = p.t0.elapsed().as_nanos() as u64;
    let s = &mut h.stats;
    s.last_pause_ns = pause;
    s.max_pause_ns = s.max_pause_ns.max(pause);
    s.total_pause_ns += pause;
    if p.kind != P_YOUNG {
        h.full_gc_ns += pause;
    }
    h.pauses.push((p.kind, pause));
    let cpu = thread_cpu_ns().saturating_sub(p.cpu0);
    h.pauses_cpu.push(cpu);
    let tr = TRACE_NS.load(Ordering::Relaxed);
    let lim = PAUSE_LIMIT_NS.load(Ordering::Relaxed);
    let over = lim != 0 && pause > lim;
    if over {
        // descheduling (wall >> cpu) is reported apart from real GC work
        if cpu > lim {
            PAUSE_OVER.fetch_add(1, Ordering::Relaxed);
        } else {
            PAUSE_OVER_DESCHED.fetch_add(1, Ordering::Relaxed);
        }
    }
    if (tr != 0 && pause > tr) || over {
        let mut d = String::new();
        let mut sum = 0;
        for i in 0..NPHASES {
            let x = h.stats.phase_ns[i] - p.ph0[i];
            sum += x;
            if x >= 1000 {
                d.push_str(&format!(" {}={:.3}", PHASE_NAMES[i], x as f64 / 1e6));
            }
        }
        // stop: stopping the world (before `ph0`); other: untimed work
        let stop = p.stop_ns;
        d.push_str(&format!(" stop={:.3} other={:.3} cpu={:.3}", stop as f64 / 1e6, pause.saturating_sub(sum + stop) as f64 / 1e6, cpu as f64 / 1e6));
        eprintln!(
            "JDGC {} {} {:.3}ms{} marked={} remset={} young_limit_kb={} gc={} minflt={} nivcsw={}",
            if over { "PAUSE_LIMIT" } else { "trace" },
            PAUSE_NAMES[p.kind as usize],
            pause as f64 / 1e6,
            d,
            h.stats.last_marked,
            PAUSE_REMSET.load(Ordering::Relaxed),
            h.young_limit >> 10,
            h.gc_count,
            rusage_thread().0 - p.ru0.0,
            rusage_thread().1 - p.ru0.1
        );
    }
}

fn timed<R>(h: &mut Heap, ph: usize, f: impl FnOnce(&mut Heap) -> R) -> R {
    let t = Instant::now();
    let r = f(h);
    h.stats.phase_ns[ph] += t.elapsed().as_nanos() as u64;
    r
}

/// Collect every thread's remembered objects (and retire TLABs if asked).
unsafe fn take_remsets(h: &mut Heap, tg: &Threads, retire_tlabs: bool) -> Vec<usize> {
    let mut remset: Vec<usize> = core::mem::take(&mut *lock(&GLOBAL_REMSET));
    for &r in tg.list.iter() {
        if retire_tlabs {
            retire(h, &mut (*r).tlab);
        }
        remset.extend((*r).remset.drain(..).map(|p| p as usize));
    }
    remset
}

unsafe fn unpin(h: &mut Heap) {
    for p in core::mem::take(&mut h.pinned) {
        (*p).flags &= !GC_PINNED;
    }
}

unsafe fn scan_providers(v: &mut Visitor) {
    let roots: Vec<RootFn> = lock(&ROOTS).clone();
    for f in roots {
        f(v);
    }
}

/// Roots + stacks + owner-gated coroutine stacks, marking to completion or
/// until the budget runs out. Returns true if marking is complete.
unsafe fn mark_from_roots(h: &mut Heap, v: &mut Visitor, tg: &Threads, b: &mut Budget, marked: &mut u64) -> bool {
    timed(h, PH_ROOTS, |_| scan_providers(v));
    timed(h, PH_STACKS, |_| {
        for &r in tg.list.iter() {
            scan_thread(r, v);
        }
    });
    let ranges: Vec<(usize, usize, usize)> = lock(&STACK_RANGES).values().copied().collect();
    let mut done = vec![false; ranges.len()];
    loop {
        if !timed(h, PH_MARK, |_| v.drain(b, marked)) {
            return false;
        }
        let mut progress = false;
        let t = Instant::now();
        for (i, &(owner, lo, hi)) in ranges.iter().enumerate() {
            if done[i] {
                continue;
            }
            if owner != 0 {
                let alive = match &v.verify {
                    Some(s) => s.contains(&owner),
                    None => is_marked(owner as *mut Header),
                };
                if !alive {
                    continue;
                }
            }
            done[i] = true;
            progress = true;
            let mut a = lo;
            while a < hi {
                v.visit_conservative(core::ptr::read_volatile(a as *const u64));
                a += 8;
            }
        }
        h.stats.phase_ns[PH_STACKS] += t.elapsed().as_nanos() as u64;
        if !progress {
            return true;
        }
    }
}

/// Debug verifier: with the world stopped and marking complete, re-mark
/// everything reachable (precise + conservative) into a side set and check
/// that each reachable object carries `GC_MARK` (a missed barrier shows up
/// here). Aborts with a report on failure.
unsafe fn verify(h: &mut Heap, tg: &Threads, what: &str) {
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*idx, false, Vec::new());
    v.verify = Some(HashSet::new());
    let mut n = 0;
    mark_from_roots(h, &mut v, tg, &mut Budget::unlimited(), &mut n);
    if !v.missing.is_empty() {
        eprintln!("JDGC verify ({what}): {} reachable objects are unmarked (missed write barrier?)", v.missing.len());
        for &(p, from) in v.missing.iter().take(20) {
            let (fk, ff, fc) = if from != 0 {
                let f = from as *const Header;
                ((*f).kind_bits() as i32, (*f).flags, (*f).class.0)
            } else {
                (-1, 0, 0)
            };
            eprintln!(
                "  {p:#x} kind={} flags={:#x} class={:#x} referenced from {from:#x} (kind {fk} flags={ff:#x} class={fc:#x})",
                (*(p as *const Header)).kind_bits(),
                (*(p as *const Header)).flags,
                (*(p as *const Header)).class.0
            );
        }
        // the unbarriered store is usually recent: the allocating code is
        // often the culprit
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
        std::process::abort();
    }
    if !v.fwd_refs.is_empty() {
        eprintln!("JDGC verify ({what}): {} references to evacuated (forwarded) objects remain", v.fwd_refs.len());
        for &(p, from) in v.fwd_refs.iter().take(20) {
            let src = match from {
                0 => "a root slot".to_string(),
                1 => "a conservative root (should have pinned it)".to_string(),
                f => format!("{f:#x} (kind {})", (*(f as *const Header)).kind_bits()),
            };
            eprintln!("  {p:#x} moved to {:#x}, referenced from {src}", (*(p as *const Header)).class.0);
        }
        std::process::abort();
    }
    h.stats.verified += 1;
}

/// Weak slots and weak callbacks (marking complete, world stopped).
unsafe fn process_weak(h: &mut Heap) {
    timed(h, PH_WEAK, |_| {
        let slots: Vec<usize> = lock(&WEAK_SLOTS).iter().copied().collect();
        for s in slots {
            let slot = s as *mut Value;
            let val = *slot;
            if val.is_heap() {
                if is_fwd(val.as_ptr()) {
                    *slot = (*val.as_ptr()).class;
                } else if (*val.as_ptr()).flags & GC_MARK == 0 {
                    *slot = Value::NIL;
                }
            }
        }
        let cbs: Vec<WeakFn> = lock(&WEAK_CBS).clone();
        for cb in cbs {
            cb(&WeakCtx { _p: () });
        }
    });
}

/// `JDRUBY_GC_YOUNG_INC=0`: young collections mark in one pause (no budget).
fn young_incremental() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_YOUNG_INC").map_or(true, |s| s != "0"))
}

/// Runaway factor (allocation since the collection started over its
/// budget) past which a collection finishes in one unbounded pause.
const RUNAWAY_HARD: usize = 64;
/// Longest pause a runaway slice is given.
const RUNAWAY_CAP_NS: u64 = 380_000;
/// Slice length for a runaway of factor `k` (>= 4): grows linearly from
/// `base` and is capped at `RUNAWAY_CAP_NS` (never below `base`).
pub(crate) fn runaway_ns(base: u64, k: usize) -> u64 {
    (base + base * (k.saturating_sub(4) as u64) / 4).min(RUNAWAY_CAP_NS.max(base))
}

fn young_budget_ns(h: &Heap) -> u64 {
    let ns = if h.cfg.young_pause_ns != 0 { h.cfg.young_pause_ns } else { h.cfg.slice_ns }.max(1);
    ns * 3 / 4
}

/// Budget of one young pause.
fn young_budget(h: &Heap) -> Budget {
    if !young_incremental() {
        return Budget::unlimited();
    }
    if h.cfg.stress {
        // many tiny slices: exercises the incremental path
        return Budget::new(u64::MAX / 4, 200);
    }
    let ns = if h.cfg.young_pause_ns != 0 { h.cfg.young_pause_ns } else { h.cfg.slice_ns }.max(1);
    // stopping the world, roots and finishing take part of the pause
    Budget::new(ns * 3 / 4, usize::MAX)
}

/// Process pending remembered-set entries under the budget. False when the
/// budget ran out first.
unsafe fn young_remset(h: &mut Heap, v: &mut Visitor, pend: &mut Vec<usize>, cur: &mut Option<(usize, usize)>, b: &mut Budget) -> bool {
    timed(h, PH_REMSET, |_| {
        if let Some((o, c)) = cur.take() {
            if let Some(c) = scan_cards_from(v, o, c, b) {
                *cur = Some((o, c));
                return false;
            }
        }
        while let Some(e) = pend.pop() {
            if e & 1 != 0 {
                PAUSE_REMSET.fetch_add(1, Ordering::Relaxed);
                let t0 = Instant::now();
                let dl = b.deadline.map(|d| d.saturating_duration_since(t0).as_micros());
                let cs0 = CARD_SCANNED.load(Ordering::Relaxed);
                let r = scan_cards_from(v, e & !1, 0, b);
                let cs = CARD_SCANNED.load(Ordering::Relaxed) - cs0;
                if TRACE_NS.load(Ordering::Relaxed) != 0 && t0.elapsed().as_nanos() as u64 > TRACE_NS.load(Ordering::Relaxed) / 4 {
                    let sz = (*v.idx).large.get(&(e & !1)).copied().unwrap_or(0);
                    let cards = crate::heap::cards_of(e & !1);
                    let nc = sz >> crate::heap::CARD_SHIFT;
                    let dirty = (0..nc).filter(|&c| *cards.add(c) != 0).count();
                    eprintln!("JDGC trace   card entry size={sz} cards={nc} scanned={} refs={} still_nonzero={dirty} resume={r:?}", cs & 0xffff_ffff, cs >> 32);
                    eprintln!("JDGC trace   (cont) resume={r:?} deadline_us={dl:?} unlimited={} {:.3}ms", b.deadline.is_none() && b.work == usize::MAX, t0.elapsed().as_nanos() as f64 / 1e6);
                }
                if let Some(c) = r {
                    *cur = Some((e & !1, c));
                    return false;
                }
                continue;
            }
            rescan_entry(v, e);
            let w = core::mem::take(&mut v.work);
            if b.spend(1 + w / 8) && !pend.is_empty() {
                return false;
            }
        }
        true
    })
}

/// Young collection. Caller holds the heap lock.
///
/// **Incremental young marking.** A young collection marks under a pause
/// budget (`young_budget`). If survival is high (a big structure being
/// built), marking does not finish in the first pause: its state is kept in
/// `Cycle::Young` and continued in later pauses (`young_slice`, from the
/// allocation slow path), exactly like the marking of a full cycle and with
/// the same incremental-update argument: old objects and objects marked so
/// far carry `GC_MARK`, so the unchanged barrier remembers every black object
/// that receives an unmarked reference and the next pause retraces it.
/// Objects allocated meanwhile start unmarked; the terminating pause
/// (`young_mark`, `term`) retires the TLABs, drains every remembered set
/// and rescans all roots, so the reachable ones are marked, and sweeps all
/// young blocks (including the new ones). The difference from a one-pause
/// collection is only who gets the remembered bits: entries of `rem` (old
/// objects referring to aging ones) get `GC_REM`/`GC_CREM` only at the end
/// (`Visitor::defer_rem`), because an object carrying the bit is not
/// remembered by the barrier.
pub unsafe fn collect_young(h: &mut Heap) {
    let pz = pause_begin(h, P_YOUNG);
    // normally empty: collections wait for the lazy sweep
    timed(h, PH_SWEEP, |h| finish_sweep(h));
    let remset = timed(h, PH_MISC, |h| {
        unpin(h);
        take_remsets(h, &pz.tg, true)
    });
    h.card_tag ^= 1;
    let st = YoungState {
        stack: Vec::with_capacity(4096),
        ranges: Vec::new(),
        aging: Vec::new(),
        rem: Vec::new(),
        new_large: HashSet::new(),
        pend: remset,
        card_cur: None,
        card_tag: h.card_tag,
        epoch: h.stats.young_collections + 1,
        roots_pending: false,
        tenure: h.tenure_all,
        marked: 0,
        attempts: 0,
    };
    let mut b = young_budget(h);
    young_mark(h, pz, Box::new(st), &mut b, true);
}

/// Continue an incremental young collection in a new pause.
unsafe fn young_slice(h: &mut Heap, mut b: Budget) {
    let Cycle::Young(st) = core::mem::replace(&mut h.cycle, Cycle::Idle) else { return };
    let pz = pause_begin(h, P_YOUNG);
    young_mark(h, pz, st, &mut b, false);
}

/// One pause of young marking. `first`: the pause that started the
/// collection (remembered sets taken, TLABs retired: it is a termination
/// attempt already).
unsafe fn young_mark(h: &mut Heap, pz: Pause, mut st: Box<YoungState>, b: &mut Budget, first: bool) {
    let idx_guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*idx_guard, true, core::mem::take(&mut st.stack));
    v.tenure = st.tenure;
    v.card_tag = st.card_tag;
    // big slices inside large objects are scanned in budgeted chunks
    v.split = young_incremental();
    v.defer_rem = young_incremental();
    v.ranges = core::mem::take(&mut st.ranges);
    v.aging = core::mem::take(&mut st.aging);
    v.rem = core::mem::take(&mut st.rem);
    v.new_large = core::mem::take(&mut st.new_large);
    let mut marked = st.marked;
    let mut pend = core::mem::take(&mut st.pend);
    if !first {
        // barrier buffers: black objects that received unmarked references
        pend.extend(take_remsets(h, &pz.tg, false));
    }
    let mut cur = st.card_cur.take();
    v.epoch = st.epoch;
    v.root_quota = if young_incremental() { root_quota_for(h, b) } else { usize::MAX };
    let mut done = young_remset(h, &mut v, &mut pend, &mut cur, b);
    marked += core::mem::take(&mut v.marked_extra);
    if done && st.roots_pending && !first {
        // root lists an earlier pause left unvisited (`Visitor::root_quota`)
        timed(h, PH_ROOTS, |_| scan_providers(&mut v));
        st.roots_pending = core::mem::take(&mut v.roots_incomplete);
    }
    done = done && timed(h, PH_MARK, |_| v.drain(b, &mut marked));
    if done && first {
        done = mark_from_roots(h, &mut v, &pz.tg, b, &mut marked);
        st.roots_pending = core::mem::take(&mut v.roots_incomplete);
        done &= !st.roots_pending;
        st.attempts += 1;
    } else if done && !st.roots_pending {
        // termination attempt: everything allocated so far becomes part of
        // this collection; all roots are rescanned in this pause
        let force = st.attempts >= 8;
        let mut tb = if force { Budget::unlimited() } else { core::mem::replace(b, Budget::unlimited()) };
        v.root_quota = v.root_quota.min(root_quota_for(h, &tb));
        let more = timed(h, PH_MISC, |h| take_remsets(h, &pz.tg, true));
        pend.extend(more);
        done = young_remset(h, &mut v, &mut pend, &mut cur, &mut tb);
        marked += core::mem::take(&mut v.marked_extra);
        if done {
            done = mark_from_roots(h, &mut v, &pz.tg, &mut tb, &mut marked);
            st.roots_pending = core::mem::take(&mut v.roots_incomplete);
            done &= !st.roots_pending;
            st.attempts += u32::from(!st.roots_pending);
        }
    } else {
        done = false;
    }
    h.pinned.append(&mut v.pinned);
    if !done {
        st.stack = core::mem::take(&mut v.stack);
        st.ranges = core::mem::take(&mut v.ranges);
        st.aging = core::mem::take(&mut v.aging);
        st.rem = core::mem::take(&mut v.rem);
        st.new_large = core::mem::take(&mut v.new_large);
        st.pend = pend;
        st.card_cur = cur;
        st.marked = marked;
        drop(v);
        drop(idx_guard);
        h.cycle = Cycle::Young(st);
        h.stats.young_slices += 1;
        // assist ramp (as for full cycles): the more the mutator allocated
        // since this collection started, the closer the next pause
        let during = h.young_alloc.saturating_sub(h.young_limit);
        let quarter = (h.young_limit / 4).max(1);
        h.next_slice = h.young_alloc + (h.cfg.slice_bytes >> (during / quarter).min(6));
        pause_end(h, pz);
        return;
    }
    debug_assert!(pend.is_empty());
    let tm = Instant::now();
    let aging = core::mem::take(&mut v.aging);
    let mut rem = core::mem::take(&mut v.rem);
    drop(v);
    drop(idx_guard);
    if young_incremental() {
        // deferred remembered bits (see `collect_young`); duplicates are
        // possible because the bits were not set while marking
        rem.sort_unstable();
        rem.dedup();
        rem.retain(|&e| {
            let bit = if e as usize & 1 != 0 { GC_CREM } else { GC_REM };
            let o = (e as usize & !1) as *mut Header;
            if (*o).flags & bit != 0 {
                return false;
            }
            (*o).flags |= bit;
            true
        });
    }
    h.stats.phase_ns[PH_MISC] += tm.elapsed().as_nanos() as u64;
    young_finish(h, pz, aging, rem, marked);
}

/// Marking of a young collection is complete (world stopped): weak
/// processing, young sweep set-up, pacing.
unsafe fn young_finish(h: &mut Heap, pz: Pause, aging: Vec<*mut Header>, rem: Vec<*mut Header>, marked: u64) {
    if h.cfg.verify {
        verify(h, &pz.tg, "young");
    }
    process_weak(h);

    timed(h, PH_SWEEP, |h| {
        // Large young objects: swept here (aging needs the header bits).
        let large = core::mem::take(&mut h.young_large);
        for p in large {
            let o = p as *mut Header;
            let f = (*o).flags;
            if f & GC_MARK == 0 {
                if finalize(o) {
                    h.stats.finalized_objects += 1;
                }
                h.stats.freed_objects += 1;
                let sz = INDEX.write().unwrap_or_else(|e| e.into_inner()).large.remove(&p).unwrap_or(0);
                h.large_bytes -= sz;
                free_large(p, sz);
            }
        }
        // Aging: survivors seen for the first time stay young.
        for &p in aging.iter() {
            let f = (*p).flags;
            (*p).flags = f & !(GC_MARK | GC_AGING);
            if f & GC_LARGE != 0 {
                h.young_large.push(p as usize);
            }
        }
        // Replaced old buffers (`retire_buffer`): free the ones no
        // conservative root pinned and no card entry names (the remembered
        // sets were drained at pause start; `rem` entries carry GC_CREM).
        for p in core::mem::take(&mut h.retired) {
            let o = p as *mut Header;
            if (*o).flags & (GC_PINNED | GC_CREM) != 0 {
                h.retired.push(p);
                continue;
            }
            if finalize(o) {
                h.stats.finalized_objects += 1;
            }
            h.stats.freed_objects += 1;
            let sz = INDEX.write().unwrap_or_else(|e| e.into_inner()).large.remove(&p).unwrap_or(0);
            h.large_bytes -= sz;
            free_large(p, sz);
        }
        // Young blocks become pending sweep (and leave the free lists).
        let yb = core::mem::take(&mut h.young_blocks);
        for &b in yb.iter() {
            *list_state(b) = LS_NONE;
        }
        h.sweep = yb;
        wake_sweepers();
        h.sweep_aged = !aging.is_empty();
        h.sweep_full = false;
        h.trim_pending = true;
    });
    if !rem.is_empty() {
        timed(h, PH_MISC, |_| lock(&GLOBAL_REMSET).extend(rem.iter().map(|&p| p as usize)));
    }
    h.young_alloc = 0;
    h.young_large_alloc = 0;
    h.ext_at_gc = EXTERNAL.load(Ordering::Relaxed);
    h.gc_count += 1;
    h.stats.young_collections += 1;
    h.stats.last_marked = marked;
    adapt_tenure(h, marked);
    pause_end(h, pz);
    adapt_young_limit(h);
    // pacing: used lines as of the last sweep of every block (the young
    // blocks of this collection are counted as before their sweep)
    let ext = EXTERNAL.load(Ordering::Relaxed).max(0) as usize;
    let used = h.used_lines.max(0) as usize * LINE_SIZE + h.large_bytes;
    if !h.need_full && used + ext > h.full_trigger.min(h.full_threshold) {
        h.need_full = true;
    }
}

/// Adaptive tenuring. Aging keeps a first-time survivor young for one more
/// collection, so a phase in which most of the young space survives (a big
/// structure being built) marks every object in two pauses and sweeps its
/// lines twice. When the objects traced by a young collection exceed half
/// of the objects allocated since the previous one, the next collection
/// promotes first-time survivors directly; aging resumes when survival
/// drops below a quarter (hysteresis). `JDRUBY_GC_TENURE=0` disables it.
fn adapt_tenure(h: &mut Heap, marked: u64) {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let off = *OFF.get_or_init(|| std::env::var("JDRUBY_GC_TENURE").map_or(false, |s| s == "0"));
    let objs = h.stats.allocated_objects.saturating_sub(h.young_objs0);
    h.young_objs0 = h.stats.allocated_objects;
    if off || h.cfg.stress || objs < 1024 {
        h.tenure_all = false;
        return;
    }
    if marked * 2 > objs {
        h.tenure_all = true;
    } else if marked * 4 < objs {
        h.tenure_all = false;
    }
}

/// Young space sizing by pause target: a young pause costs roughly roots +
/// remembered set + survivors, and survivors are bounded by the young size.
/// Shrink the young space when the last pause exceeded the target
/// (`Config::slice_ns`), grow it back (up to the configured size) when it was
/// well below.
fn adapt_young_limit(h: &mut Heap) {
    if h.cfg.stress {
        return;
    }
    let max = crate::heap::young_limit_for(&h.cfg);
    let min = (256usize << 10).min(max);
    let target = if h.cfg.young_pause_ns != 0 { h.cfg.young_pause_ns } else { h.cfg.slice_ns }.max(1) as f64;
    let last = h.stats.last_pause_ns as f64;
    let cur = h.young_limit as f64;
    let next = if last > target {
        cur * (target / last).max(0.25) * 0.9
    } else if last < target * 0.5 {
        cur * 1.25
    } else {
        cur
    };
    h.young_limit = (next as usize).clamp(min, max) & !(BLOCK_SIZE - 1);
}

/// Retrace remembered (black) objects now.
unsafe fn retrace(v: &mut Visitor, remset: &[usize]) {
    // Big slices of retraced objects are range-queued too (budgeted), so a
    // whole-remembered big Array cannot make one slice long. An object
    // remembered in every slice re-queues its range each time; termination
    // is forced after 8 attempts, so this cannot livelock.
    for &o in remset.iter() {
        rescan_entry(v, o);
    }
    v.work = 0;
}

/// Start a full cycle (world stopped by the caller's pause).
unsafe fn cycle_begin(h: &mut Heap) {
    finish_sweep(h);
    // the cycle sweeps replaced buffers like any unreachable object
    h.retired.clear();
    h.retired_cycle.clear();
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let large: Vec<usize> = idx.large.keys().copied().collect();
    drop(idx);
    h.cycle = Cycle::Clearing { blocks: h.blocks.clone(), next: 0, large };
    h.cycle_start_alloc = h.young_alloc;
    h.cycle_start_large = h.young_large_alloc;
    h.old_at_cycle = h.used_lines.max(0) as usize * LINE_SIZE + h.large_bytes;
}

/// Allocation that counts toward "runaway" (marking slower than the
/// mutator, which finishes a collection in one unbounded pause): bytes of
/// large objects count 1/8. One big buffer (a Hash table or Array growing
/// to tens of MB) is a single allocation that adds no small-object work
/// beyond its own (budgeted, range-split) scan; counting it fully turned the
/// next slice into a whole-table scan (hash_ops 2.9 ms, array_ops 2.2 ms
/// young pauses). Slices still run per `next_slice`, which counts all bytes.
#[inline]
fn runaway_bytes(alloc: usize, large: usize) -> usize {
    alloc.saturating_sub(large) + large / 8
}

/// One bounded step of the full cycle. Returns true when the cycle ended.
unsafe fn cycle_step(h: &mut Heap, tg: &Threads, b: &mut Budget, pz_kind: &mut u8) -> bool {
    if let Cycle::Clearing { .. } = h.cycle {
        *pz_kind = P_CLEAR;
        let t = Instant::now();
        let mut finished = false;
        if let Cycle::Clearing { blocks, next, large } = &mut h.cycle {
            for p in large.drain(..) {
                (*(p as *mut Header)).flags &= !(GC_MARK | GC_REM | GC_CREM);
                let sz = INDEX.read().unwrap_or_else(|e| e.into_inner()).large.get(&p).copied().unwrap_or(0);
                let n = (sz + (1 << crate::heap::CARD_SHIFT) - 1) >> crate::heap::CARD_SHIFT;
                core::ptr::write_bytes(crate::heap::cards_of(p), 0, n);
            }
            while *next < blocks.len() {
                clear_block(blocks[*next], h.cfg.verify);
                *next += 1;
                if b.spend(64) {
                    break;
                }
            }
            finished = *next >= blocks.len();
        }
        h.stats.phase_ns[PH_CLEAR] += t.elapsed().as_nanos() as u64;
        if !finished {
            return false;
        }
        // Marking starts: remembered objects of before are meaningless now
        // (every REM bit was cleared with the marks).
        let _ = take_remsets(h, tg, false);
        unpin(h);
        select_candidates(h, tg);
        let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
        let mut v = Visitor::new(&*idx, false, Vec::with_capacity(4096));
        v.split = true;
        v.evac = !h.evac_blocks.is_empty();
        v.stw = h.evac_stw;
        v.epoch = full_epoch(h);
        v.root_quota = root_quota_for(h, b);
        timed(h, PH_ROOTS, |_| scan_providers(&mut v));
        let roots_pending = v.roots_incomplete;
        timed(h, PH_STACKS, |_| {
            for &r in tg.list.iter() {
                scan_thread(r, &mut v);
            }
        });
        h.pinned.append(&mut v.pinned);
        h.evac_slots.append(&mut v.slots);
        h.evac_nh.append(&mut v.nh);
        h.cycle = Cycle::Marking { stack: core::mem::take(&mut v.stack), ranges: core::mem::take(&mut v.ranges), attempts: 0, roots_pending };
        return false;
    }
    let (stack, ranges, attempts, mut roots_pending) = match core::mem::replace(&mut h.cycle, Cycle::Idle) {
        Cycle::Marking { stack, ranges, attempts, roots_pending } => (stack, ranges, attempts, roots_pending),
        _ => return true,
    };
    *pz_kind = P_SLICE;
    let idx_guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*idx_guard, false, stack);
    v.split = true;
    v.ranges = ranges;
    v.evac = !h.evac_blocks.is_empty();
    v.stw = h.evac_stw;
    if !h.evac_stw {
        // non-heap slots of earlier pauses may be stale
        h.evac_nh.clear();
    }
    let mut marked = 0u64;
    // barrier buffers: retrace black objects that received white references
    let remset = timed(h, PH_REMSET, |h| take_remsets(h, tg, false));
    timed(h, PH_REMSET, |_| retrace(&mut v, &remset));
    v.epoch = full_epoch(h);
    v.root_quota = root_quota_for(h, b);
    if roots_pending {
        timed(h, PH_ROOTS, |_| scan_providers(&mut v));
        roots_pending = core::mem::take(&mut v.roots_incomplete);
    }
    let mut done = timed(h, PH_MARK, |_| v.drain(b, &mut marked)) && !roots_pending;
    let mut tried_term = done;
    if done {
        // termination attempt: rescan roots, drain again in this pause
        let force = attempts >= 8;
        let mut tb = if force { Budget::unlimited() } else { core::mem::replace(b, Budget::unlimited()) };
        let remset = take_remsets(h, tg, false);
        retrace(&mut v, &remset);
        if TRACE_NS.load(Ordering::Relaxed) != 0 {
            let rw: usize = v.ranges.iter().map(|r| r.1 & RANGE_WORDS).sum();
            eprintln!("JDGC trace   term attempt={attempts} force={force} remset={} ranges={} range_words={rw} stack={}", remset.len(), v.ranges.len(), v.stack.len());
        }
        // stores into marked candidates were not barriered (they look
        // white to the barrier): retrace them all, a bounded amount
        retrace_candidates(&h.evac_blocks, &mut v);
        v.root_quota = v.root_quota.min(root_quota_for(h, &tb));
        done = mark_from_roots(h, &mut v, tg, &mut tb, &mut marked);
        if v.roots_incomplete {
            done = false;
            tried_term = false;
            roots_pending = true;
        }
        if done {
            // anything remembered meanwhile was in this pause: none
            debug_assert!(tg.list.iter().all(|&r| (*r).remset.is_empty()));
        }
    }
    h.pinned.append(&mut v.pinned);
    h.evac_slots.append(&mut v.slots);
    h.evac_nh.append(&mut v.nh);
    h.stats.last_marked += marked;
    if !done {
        let (st, rg) = (core::mem::take(&mut v.stack), core::mem::take(&mut v.ranges));
        drop(v);
        h.cycle = Cycle::Marking { stack: st, ranges: rg, attempts: attempts + u32::from(tried_term), roots_pending };
        return false;
    }
    drop(v);
    drop(idx_guard);
    *pz_kind = P_TERM;
    cycle_finish(h, tg);
    true
}

/// Pick the evacuation candidates of a cycle (marking starts; world
/// stopped): sparse blocks by live bytes at their last sweep, emptiest
/// first, up to the cycle's copy budget. TLABs are retired and candidates
/// leave the allocator lists, so nothing is allocated into them during the
/// cycle.
unsafe fn select_candidates(h: &mut Heap, tg: &Threads) {
    h.evac_blocks.clear();
    h.evac_slots.clear();
    h.evac_nh.clear();
    let budget = if h.evac_stw { h.cfg.evac_sync_bytes } else { h.cfg.evac_bytes };
    if budget == 0 || h.cfg.evac_pct == 0 {
        return;
    }
    let data = USABLE_LINES * LINE_SIZE;
    let thr = data * h.cfg.evac_pct.min(100) / 100;
    let mut c: Vec<(u32, usize)> = Vec::new();
    for &b in h.blocks.iter() {
        let live = *live_bytes(b);
        // `young`: received allocation since its last sweep (live unknown)
        if *young(b) == 0 && live != 0 && (live as usize) < thr && *free_lines(b) != USABLE_LINES as u32 {
            c.push((live, b));
        }
    }
    if c.is_empty() {
        return;
    }
    c.sort_unstable();
    for &r in tg.list.iter() {
        retire(h, &mut (*r).tlab);
    }
    let mut sum = 0usize;
    for (live, b) in c {
        if sum + live as usize > budget {
            break;
        }
        sum += live as usize;
        *evac_flag(b) = 1;
        *list_state(b) = LS_NONE;
        h.evac_blocks.push(b);
    }
    h.stats.evac_blocks += h.evac_blocks.len() as u64;
}

/// Termination: trace every marked candidate again (see `Visitor::mark`).
unsafe fn retrace_candidates(blocks: &[usize], v: &mut Visitor) {
    for &b in blocks {
        for_each_start(b, |g| {
            if bm_get(b, OFF_MARK_BM, g) {
                let p = (b + g * GRANULE) as *mut Header;
                v.cur = p;
                trace_obj(p, v);
            }
        });
    }
    v.cur = core::ptr::null_mut();
    v.work = 0;
}

/// Bump allocation of evacuation copies (world stopped, no collection):
/// holes of recyclable blocks first, then free blocks, then a new chunk.
unsafe fn evac_alloc(h: &mut Heap, t: &mut crate::thread::Tlab, size: usize) -> Option<usize> {
    use crate::heap::{close_tlab, grow, next_hole, pop_list};
    loop {
        if t.limit != 0 && t.cursor + size <= t.limit {
            let p = t.cursor;
            t.cursor += size;
            return Some(p);
        }
        close_tlab(t);
        t.cursor = 0;
        t.limit = 0;
        if next_hole(t, size, false) {
            continue;
        }
        let b = match pop_list(&mut h.recyclable, LS_RECYCLABLE).or_else(|| pop_list(&mut h.free, LS_FREE)) {
            Some(b) => b,
            None => {
                if !grow(h) {
                    return None;
                }
                continue;
            }
        };
        *released_flag(b) = 0;
        t.block = b;
        t.next_line = META_LINES;
    }
}

/// Update one recorded slot: `(slot, off)` held `old + off` for a
/// candidate `old` when it was recorded. A slot inside an object that was
/// itself moved is updated in the copy. Slots overwritten since then (no
/// longer pointing at a forwarded candidate) are left alone.
#[inline]
unsafe fn patch(idx: &Index, s: usize, off: usize) -> bool {
    let mut s = s;
    if let Some(o) = idx.find(s, true) {
        if is_fwd(o) {
            s = (*o).class.0 as usize + (s - o as usize);
        }
    }
    let w = *(s as *const usize);
    if w < off + 4096 {
        return false;
    }
    let o = w - off;
    if o & 7 != 0 || idx.chunk_of(o).is_none() {
        return false;
    }
    let b = block_of(o);
    if o - b < DATA_START || *evac_flag(b) == 0 || !bm_get(b, OFF_START_BM, granule(o)) {
        return false;
    }
    let p = o as *mut Header;
    if !is_fwd(p) {
        return false;
    }
    *(s as *mut usize) = (*p).class.0 as usize + off;
    true
}

/// Copy the movable live objects of the candidate blocks out (marking
/// complete, world stopped, TLABs retired), leave forwarding headers, then
/// update every recorded slot. Candidates that stay get `GC_MARK`.
unsafe fn evacuate(h: &mut Heap) {
    let blocks = core::mem::take(&mut h.evac_blocks);
    let limit = 2 * if h.evac_stw { h.cfg.evac_sync_bytes } else { h.cfg.evac_bytes };
    let mut to = crate::thread::Tlab::default();
    let (mut moved, mut bytes, mut stayed) = (0u64, 0usize, 0u64);
    for &b in blocks.iter() {
        let mut starts = Vec::new();
        for_each_start(b, |g| {
            if bm_get(b, OFF_MARK_BM, g) {
                starts.push(g);
            }
        });
        for g in starts {
            let p = (b + g * GRANULE) as *mut Header;
            let f = (*p).flags;
            let k = (f & 0xff) as usize;
            let can = CAN_MOVE[k].load(Ordering::Relaxed);
            let size = (find_end(b, g) - g + 1) * GRANULE;
            let movable = can != 0
                && f & (GC_PINNED | GC_NOMOVE | jdruby_abi::FL_FINALIZE | jdruby_abi::FL_EXIVAR) == 0
                && bytes + size <= limit
                && core::mem::transmute::<usize, CanMoveFn>(can)(p);
            let dst = if movable { evac_alloc(h, &mut to, size) } else { None };
            let Some(d) = dst else {
                (*p).flags = f | GC_MARK;
                stayed += 1;
                continue;
            };
            core::ptr::copy_nonoverlapping(p as *const u8, d as *mut u8, size);
            let db = block_of(d);
            bm_set(db, OFF_START_BM, granule(d));
            bm_set(db, OFF_MARK_BM, granule(d));
            if FINALIZE[k].load(Ordering::Relaxed) != 0 {
                *fin_flag(db) = 1;
            }
            let nh = d as *mut Header;
            (*nh).flags = f | GC_MARK;
            let mv = MOVED[k].load(Ordering::Relaxed);
            if mv != 0 {
                core::mem::transmute::<usize, MoveFn>(mv)(p, nh);
            }
            (*p).flags = FWD;
            (*p).class = Value(d as u64);
            bm_clear(b, OFF_MARK_BM, g);
            moved += 1;
            bytes += size;
        }
    }
    crate::heap::close_tlab(&mut to);
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut n = 0u64;
    for (s, off) in core::mem::take(&mut h.evac_slots).into_iter().chain(core::mem::take(&mut h.evac_nh)) {
        n += patch(&idx, s, off) as u64;
    }
    drop(idx);
    for &b in blocks.iter() {
        *evac_flag(b) = 0;
    }
    h.stats.moved_objects += moved;
    h.stats.moved_bytes += bytes as u64;
    h.stats.evac_stayed += stayed;
    h.stats.evac_slots += n;
}

/// Marking is complete (world stopped): weak processing and lazy full sweep.
unsafe fn cycle_finish(h: &mut Heap, tg: &Threads) {
    for &r in tg.list.iter() {
        retire(h, &mut (*r).tlab);
    }
    let _ = lock(&GLOBAL_REMSET).drain(..).count();
    if !h.evac_blocks.is_empty() {
        timed(h, PH_EVAC, |h| evacuate(h));
    }
    h.evac_stw = false;
    if h.cfg.verify {
        verify(h, tg, "full");
    }
    process_weak(h);
    // Buffers replaced during marking (`retire_buffer`): unreachable (their
    // single owner dropped them) but marked; unmarked here, so the large
    // sweep below frees them, unless a conservative root pinned them in this
    // cycle. hash_ops kept 48 MB of old Hash tables until the next cycle.
    for p in core::mem::take(&mut h.retired_cycle) {
        let o = p as *mut Header;
        if (*o).flags & GC_PINNED == 0 {
            (*o).flags &= !(GC_MARK | GC_REM | GC_CREM);
        }
    }
    timed(h, PH_SWEEP, |h| {
        h.free.clear();
        h.recyclable.clear();
        h.young_blocks.clear();
        h.young_large.clear();
        h.sweep = h.blocks.clone();
        wake_sweepers();
        let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
        h.sweep_large = idx.large.keys().copied().collect();
        drop(idx);
        h.sweep_full = true;
        h.sweep_live_lines = 0;
        h.trim_pending = true;
    });
    h.cycle_alloc = h.young_alloc.saturating_sub(h.cycle_start_alloc);
    h.young_alloc = 0;
    h.young_large_alloc = 0;
    h.ext_at_gc = EXTERNAL.load(Ordering::Relaxed);
    h.need_full = false;
    h.gc_count += 1;
    h.stats.full_collections += 1;
}

/// Allocation-driven GC work (caller holds the heap lock, from the slow path).
pub unsafe fn on_slow_path(h: &mut Heap) {
    if h.in_gc {
        return;
    }
    let ext = (EXTERNAL.load(Ordering::Relaxed) - h.ext_at_gc).max(0) as usize;
    if h.cfg.stress {
        h.in_gc = true;
        let _guard = InGc(h as *mut Heap);
        if !matches!(h.cycle, Cycle::Idle) {
            slice(h, Budget::new(u64::MAX / 4, 200));
        } else if h.gc_count % 4 == 3 {
            finish_sweep(h);
            let pz = pause_begin(h, P_CLEAR);
            cycle_begin(h);
            pause_end(h, pz);
            h.gc_count += 1;
        } else {
            finish_sweep(h);
            collect_young(h);
        }
        return;
    }
    // a little lazy sweeping on every slow path
    if !h.sweep.is_empty() || !h.sweep_large.is_empty() {
        sweep_some(h, &mut Budget::new(50_000, 256));
    }
    match h.cycle {
        Cycle::Idle => {
            if h.young_alloc + ext < h.young_limit {
                return;
            }
            if !h.sweep.is_empty() || !h.sweep_large.is_empty() {
                // collections wait for the sweep; sweep harder meanwhile
                if h.young_alloc < 4 * h.young_limit {
                    sweep_some(h, &mut Budget::new(h.cfg.slice_ns, usize::MAX));
                    return;
                }
                finish_sweep(h);
            }
            h.in_gc = true;
            let _guard = InGc(h as *mut Heap);
            if h.need_full {
                let pz = pause_begin(h, P_CLEAR);
                cycle_begin(h);
                let mut k = P_CLEAR;
                let mut b = Budget::new(h.cfg.slice_ns, usize::MAX);
                cycle_step(h, &pz.tg, &mut b, &mut k);
                pause_end(h, pz);
                h.next_slice = h.young_alloc + h.cfg.slice_bytes;
            } else {
                collect_young(h);
            }
        }
        Cycle::Young(_) => {
            if h.young_alloc < h.next_slice {
                return;
            }
            h.in_gc = true;
            let _guard = InGc(h as *mut Heap);
            // Runaway allocation (marking slower than the mutator): slices
            // grow with the allocation (up to RUNAWAY_CAP_NS) and come more
            // often (`next_slice`, set by `young_mark`); only a far runaway
            // (RUNAWAY_HARD x the young limit) finishes the collection in
            // one unbounded pause. (Before: unbounded at 4x.)
            let run = runaway_bytes(h.young_alloc, h.young_large_alloc);
            let lim = h.young_limit.max(1);
            let b = if run > RUNAWAY_HARD * lim {
                Budget::unlimited()
            } else if run > 4 * lim && young_incremental() && !h.cfg.stress {
                Budget::new(runaway_ns(young_budget_ns(h), run / lim), usize::MAX)
            } else {
                young_budget(h)
            };
            young_slice(h, b);
        }
        _ => {
            if h.young_alloc < h.next_slice {
                return;
            }
            h.in_gc = true;
            let _guard = InGc(h as *mut Heap);
            // assist ramp: the more the cycle has allocated (relative to the
            // old-space budget), the more often slices run; their length
            // stays bounded. Runaway allocation finishes the cycle at once.
            let during = h.young_alloc - h.cycle_start_alloc;
            let quarter = (h.full_threshold / 4).max(h.young_limit).max(1);
            let run = runaway_bytes(during, h.young_large_alloc - h.cycle_start_large);
            // runaway: longer capped slices first, unbounded only far out
            let ns = if run > RUNAWAY_HARD * 2 * quarter {
                u64::MAX / 4
            } else if run > 8 * quarter {
                runaway_ns(h.cfg.slice_ns, run / quarter / 2)
            } else {
                h.cfg.slice_ns
            };
            if TRACE_NS.load(Ordering::Relaxed) != 0 && run > 8 * quarter {
                eprintln!("JDGC trace   runaway slice during_kb={} quarter_kb={} large_kb={}", during >> 10, quarter >> 10, h.large_bytes >> 10);
            }
            slice(h, Budget::new(ns, usize::MAX));
            h.next_slice = h.young_alloc + (h.cfg.slice_bytes >> (during / quarter).min(6));
        }
    }
}

struct InGc(*mut Heap);
impl Drop for InGc {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("JDGC: panic during collection; aborting");
            std::process::abort();
        }
        unsafe { (*self.0).in_gc = false };
    }
}

unsafe fn slice(h: &mut Heap, mut b: Budget) {
    if let Cycle::Young(_) = h.cycle {
        let b = if h.cfg.stress { young_budget(h) } else { b };
        young_slice(h, b);
        return;
    }
    let pz = pause_begin(h, P_SLICE);
    let mut kind = P_SLICE;
    cycle_step(h, &pz.tg, &mut b, &mut kind);
    let mut pz = pz;
    pz.kind = kind;
    pause_end(h, pz);
}

/// Complete a running incremental young collection now (one pause).
pub unsafe fn finish_young(h: &mut Heap) {
    while let Cycle::Young(_) = h.cycle {
        young_slice(h, Budget::unlimited());
    }
}

/// Stop-the-world walk over every allocated object (lib.rs `heap_objects`).
/// The world is stopped first, then the pending sweep is finished, so `f`
/// sees exactly the objects that are not known dead; open TLAB regions are
/// closed by `pause_begin`. Forwarded old copies are skipped.
pub unsafe fn walk_heap(h: &mut Heap, f: &mut dyn FnMut(*mut Header)) {
    let pz = pause_begin(h, P_SYNC);
    finish_sweep(h);
    for &b in h.blocks.iter() {
        for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
            let mut w = *((b + OFF_START_BM + wi * 8) as *const u64);
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                let p = (b + g * GRANULE) as *mut Header;
                if !is_fwd(p) {
                    f(p);
                }
            }
        }
    }
    let large: Vec<usize> = INDEX.read().unwrap_or_else(|e| e.into_inner()).large.keys().copied().collect();
    for p in large {
        f(p as *mut Header);
    }
    pause_end(h, pz);
}

/// Tests: start a full cycle now (first clearing slice only).
#[cfg(test)]
pub unsafe fn start_cycle(h: &mut Heap) {
    finish_sweep(h);
    if matches!(h.cycle, Cycle::Idle) {
        let pz = pause_begin(h, P_CLEAR);
        cycle_begin(h);
        pause_end(h, pz);
        h.next_slice = h.young_alloc;
    }
}

/// Run a whole collection now, synchronously (GC.start, out of blocks).
/// `full`: complete (or run) a full cycle; otherwise a young collection
/// (or the completion of a running cycle). The sweep is finished too, so
/// finalizers of the dead have run when this returns.
pub unsafe fn collect_locked(h: &mut Heap, want_full: bool) {
    if h.in_gc {
        return;
    }
    h.in_gc = true;
    let _guard = InGc(h as *mut Heap);
    finish_young(h);
    finish_sweep(h);
    if want_full || h.need_full || !matches!(h.cycle, Cycle::Idle) {
        let mut pz = pause_begin(h, P_SYNC);
        if matches!(h.cycle, Cycle::Idle) {
            cycle_begin(h);
            // the whole cycle runs in this pause (see "Evacuation")
            h.evac_stw = true;
        }
        let mut k = P_SYNC;
        while !cycle_step(h, &pz.tg, &mut Budget::unlimited(), &mut k) {}
        pz.kind = P_SYNC;
        pause_end(h, pz);
    } else {
        collect_young(h);
    }
    finish_sweep(h);
}
