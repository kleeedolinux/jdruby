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
use std::sync::atomic::AtomicU64;
use std::sync::MutexGuard;
use std::time::Instant;

/// Pause kinds (for the pause log).
pub const P_YOUNG: u8 = 0;
pub const P_CLEAR: u8 = 1;
pub const P_SLICE: u8 = 2;
pub const P_TERM: u8 = 3;
pub const P_SYNC: u8 = 4;
/// Stop-the-world heap walk (ObjectSpace: `walk_heap`), not a collection.
pub const P_WALK: u8 = 5;
pub const PAUSE_NAMES: [&str; 6] = ["young", "clear", "mark", "term", "sync", "walk"];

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
    large_aging: Vec<usize>,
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
    /// a termination attempt was put off for lack of budget (once)
    term_deferred: bool,
    term_defers: u32,
    /// `Visitor::scanned` between pauses
    scanned: std::collections::HashMap<usize, u64>,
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
    /// Time left before the deadline (`u64::MAX` without one).
    pub fn remaining_ns(&self) -> u64 {
        self.deadline.map_or(u64::MAX, |d| d.saturating_duration_since(Instant::now()).as_nanos() as u64)
    }
    /// Move the deadline `ns` earlier, keeping at least `keep` ns from now.
    pub fn shrink(&mut self, ns: u64, keep: u64) {
        if let Some(d) = self.deadline {
            let now = Instant::now();
            let left = d.saturating_duration_since(now).as_nanos() as u64;
            let left = left.saturating_sub(ns).max(keep.min(left));
            self.deadline = now.checked_add(std::time::Duration::from_nanos(left));
        }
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
    /// Disabling automatic majors also disables nursery promotion.
    keep_young: bool,
    /// young collection that promotes first-time survivors too (adaptive
    /// tenuring, `Heap::tenure_all`)
    tenure: bool,
    /// object being traced (null for roots)
    cur: *mut Header,
    /// objects aged in this collection (marks dropped after the pause)
    aging: Vec<*mut Header>,
    /// Positions in `aging` that must be handled before a large allocation
    /// can be returned to the OS. Recorded in increasing order.
    large_aging: Vec<usize>,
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
    /// Registrations already prescanned in this young collection. This only
    /// schedules work. Captured variables can change even while parked.
    scanned: std::collections::HashMap<usize, u64>,
    /// gcx5: granule (address >> 20) -> block chunk holding it, for
    /// conservative words in young collections (`visit_conservative_ptr`).
    /// usize::MAX means the entire granule was absent for this pause.
    ck: [(usize, usize); CK_N],
    /// Large object that contains the last hit, or the unmapped gap
    /// between large objects that contained a miss. Consulted only after
    /// excluding small-object chunks. INDEX is read locked for the pause.
    large_interval: (usize, usize, usize),
    fast_chunks: bool,
    skip_old_blocks: bool,
    /// Old-block words skipped since the last flush to `OLD_BLOCK_SKIPS`.
    old_skips: u64,
    /// frame-allocated objects (`FL_STACK`) traced in this root scan
    /// (never marked: see `Visitor::stack_obj`)
    stack_objs: HashSet<usize>,
    /// (stack object, heap object referring to it) = escape bugs, collected
    /// by the verifier and with `JDRUBY_GC_CHECK`
    escapes: Vec<(usize, usize)>,
    /// concurrent marker (`conc_mark`, conc.rs): references are checked to
    /// be object starts, slices are clamped to their object, marks are
    /// atomic and go to `stack` ("fresh", traced after the next fence)
    conc: bool,
    /// concurrent marker: grey objects left to a pause
    deferred: Vec<*mut Header>,
    /// concurrent marker: fresh objects it reached (marked by a pause)
    fresh: Vec<*mut Header>,
    /// concurrent marker: slices of other objects (buffers) found in this
    /// round, scanned after the next fence (`conc_mark`)
    ranges_fresh: Vec<(usize, usize)>,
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
/// gcx3: the cap follows the young space (`aging_cap_scale`). Last value set
/// automatically: the cap is only moved while it still holds that value, so
/// an explicit `JDRUBY_GC_AGING_CAP` (`AGING_CAP_FIXED`) and tests that swap
/// `AGING_CAP_N` are left alone.
pub static AGING_CAP_FIXED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static AGING_CAP_AUTO: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(AGING_CAP);

/// Aging cap for a young space of `young_limit` bytes: one object per 128
/// bytes of young space, at least `AGING_CAP`. With the fixed 32k cap and
/// the live-scaled young space (rt24: ~27 MB on Rails) every young
/// collection had 40-56k first-time survivors, hit the cap and promoted all
/// of them (`cap_promote`): aging was off, in-flight request objects were
/// tenured and died in old space (25 MB of promoted garbage per full cycle,
/// 12 full cycles per 20 s; with the scaled cap: 1). A structure being built
/// (survival over half the young space) is still tenured by `adapt_tenure`.
/// `JDRUBY_GC_AGING_SCALE=0` keeps the fixed cap.
fn aging_cap_scale(young_limit: usize) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("JDRUBY_GC_AGING_SCALE").map_or(true, |s| s != "0")) || AGING_CAP_FIXED.load(Ordering::Relaxed) {
        return;
    }
    let want = AGING_CAP.max(young_limit >> 7);
    let auto = AGING_CAP_AUTO.load(Ordering::Relaxed);
    if want != auto && AGING_CAP_N.compare_exchange(auto, want, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        AGING_CAP_AUTO.store(want, Ordering::Relaxed);
    }
}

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
    (*p).flags & (GC_LARGE | crate::FL_STACK) == 0 && *evac_flag(block_of(p as usize)) != 0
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
            scanned: Default::default(),
            ck: [(0, 0); CK_N],
            large_interval: (0, 0, 0),
            fast_chunks: young && chunk_cache_on(),
            skip_old_blocks: young && old_block_skip_on(),
            old_skips: 0,
            stack_objs: HashSet::new(),
            escapes: Vec::new(),
            conc: false,
            deferred: Vec::new(),
            fresh: Vec::new(),
            ranges_fresh: Vec::new(),
            stack,
            idx,
            young,
            keep_young: false,
            tenure: false,
            cur: core::ptr::null_mut(),
            aging: Vec::new(),
            large_aging: Vec::new(),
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
    /// Root-list entries this pause may still visit (> `usize::MAX / 2`:
    /// unbounded).
    #[inline]
    pub fn root_quota_left(&self) -> usize {
        self.root_quota
    }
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
                if self.conc {
                    // a racy read may see any word: exact object starts only
                    if (*self.idx).find(v.0 as usize, false).is_some() {
                        self.mark_conc(v.as_ptr());
                    }
                    return;
                }
                if (cfg!(debug_assertions) || CHECK.load(Ordering::Relaxed)) && (*self.idx).find(v.0 as usize, false).is_none() && (*v.as_ptr()).flags & crate::FL_STACK == 0 {
                    self.bad_ref(v);
                }
                let p = v.as_ptr();
                self.mark(p);
                if self.young && (*p).flags & GC_AGING != 0 {
                    let c = self.cur;
                    if !c.is_null() && (*c).flags & (GC_AGING | GC_REM | crate::FL_STACK) == 0 {
                        if !self.defer_rem {
                            (*c).flags |= GC_REM;
                            self.rem.push(c);
                        } else if self.rem.last() != Some(&c) && (self.keep_young || !(self.aging.len() >= AGING_CAP_N.load(Ordering::Relaxed) && cap_promote())) {
                            // (past the aging cap the collection promotes
                            // every aging object and drops `rem`: growing it
                            // here only cost reallocations of a huge Vec,
                            // up to 1 ms inside one trace call)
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
                // Array: element classes (ptr / len u32 at the ABI offsets)
                let p = *((c as *const u8).add(jdruby_abi::ARY_PTR_OFFSET) as *const *const u64);
                let n = *((c as *const u8).add(jdruby_abi::ARY_LEN_OFFSET) as *const u32) as usize;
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
        let n = if self.conc {
            match self.conc_clamp(p as usize, n) {
                Some((n, false)) => n,
                Some((n, true)) => {
                    // another object's slots (a buffer): after the next fence
                    if n != 0 {
                        self.ranges_fresh.push((p as usize, n | 1 << RANGE_STRIDE_SHIFT));
                    }
                    self.work += 16;
                    return;
                }
                None => return,
            }
        } else {
            n
        };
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
        let n = if self.conc {
            match self.conc_clamp(p as usize, n * stride) {
                Some((w, false)) => w / stride.max(1),
                Some((w, true)) => {
                    let w = w / stride.max(1) * stride;
                    if w != 0 {
                        self.ranges_fresh.push((p as usize, w | stride << RANGE_STRIDE_SHIFT));
                    }
                    self.work += 16;
                    return;
                }
                None => return,
            }
        } else {
            n
        };
        let words = n * stride;
        let a = p as usize;
        if self.young && words >= 64 && self.verify.is_none() {
            if let Some((&s, &sz)) = (*self.idx).large.range(..=a).next_back() {
                let l = s as *mut Header;
                if a + words * 8 <= s + sz && (*l).flags & (GC_MARK | GC_AGING) == GC_MARK && !self.new_large.contains(&s) {
                    if watched(s) {
                        wlog(format!("JDGC watch visit_pairs skipped (old buffer) flags={:#x}", (*l).flags & 0xffff));
                    }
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
                if (cfg!(debug_assertions) || CHECK.load(Ordering::Relaxed)) && (*self.idx).find(v.0 as usize, false).is_none() && (*v.as_ptr()).flags & crate::FL_STACK == 0 {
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
        // Always, even if `l` carries GC_CREM: that bit only says an entry
        // for `l` is pending in some remembered set, and when this
        // collection processes it, `scan_cards_from` skips the cards tagged
        // here (already scanned) and clears GC_CREM, so nothing would
        // remember `l` for the next collection and its tagged cards would
        // never be rescanned: the aging references in them were freed by
        // it (the rails-new dangling Hash key: a freshly grown, adopted
        // entry buffer, GC_CREM from `adopt_buffer`, traced through its
        // Hash in the same collection; JDRUBY_GC_CHECK_LARGE caught the
        // tagged card with the buffer in no remembered set). Duplicates are
        // removed at the end (`young_mark`) or harmless (one-pause mode).
        if dirty {
            self.push_card_rem(l as usize);
        }
    }
    /// Remember large object `o` for its dirty cards after this collection.
    unsafe fn push_card_rem(&mut self, o: usize) {
        if watched(o) {
            wlog(format!("JDGC watch push_card_rem defer={} tag={}", self.defer_rem, self.card_tag));
        }
        let e = (o | 1) as *mut Header;
        if !self.defer_rem {
            (*(o as *mut Header)).flags |= GC_CREM;
            if self.rem.last() != Some(&e) {
                self.rem.push(e);
            }
        } else if self.rem.last() != Some(&e) {
            self.rem.push(e);
        }
    }
    /// A word that may or may not be a reference (stack slot, C struct field):
    /// keeps the object it points into alive and pins it.
    pub fn visit_conservative(&mut self, word: u64) {
        self.visit_conservative_ptr(word);
    }
    /// `visit_conservative`; the object `word` hit (null: none, or skipped
    /// as an old-block word).
    #[inline]
    fn visit_conservative_ptr(&mut self, word: u64) -> *mut Header {
        if word < 4096 {
            return core::ptr::null_mut();
        }
        unsafe {
            if self.fast_chunks && self.verify.is_none() && !self.evac && !self.conc {
                // gcx5: the general path below costs a candidate word three
                // page-set probes and two binary searches over the chunk
                // list (`old_block_word`, `Index::find`) before it reads
                // the block; stack words point into few chunks, so the
                // chunk of a 1 MiB granule is remembered for the pause (the
                // index is read-locked: chunks neither come nor go).
                let a = word as usize;
                let key = a >> crate::heap::PAGE_SHIFT;
                let slot = key & (CK_N - 1);
                let e = *self.ck.get_unchecked(slot);
                let mut c = 0;
                if e == (key, usize::MAX) {
                    return core::ptr::null_mut();
                }
                if e.0 == key && a.wrapping_sub(e.1) < CHUNK_SIZE {
                    c = e.1;
                } else {
                    if !(*self.idx).pages.contains(key) {
                        // Cache only a page-set miss. A gap inside a
                        // registered granule can border a large allocation.
                        *self.ck.get_unchecked_mut(slot) = (key, usize::MAX);
                        return core::ptr::null_mut();
                    }
                    if let Some(x) = (*self.idx).chunk_of(a) {
                        c = x;
                        *self.ck.get_unchecked_mut(slot) = (key, x);
                    }
                }
                if c != 0 {
                    if PAUSE_LIMIT_NS.load(Ordering::Relaxed) != 0 {
                        STACK_DIAG[4].fetch_add(1, Ordering::Relaxed);
                    }
                    let b = block_of(a);
                    // (see `old_block_word`)
                    if self.skip_old_blocks && *young(b) == 0 {
                        self.old_skips += 1;
                        return core::ptr::null_mut();
                    }
                    if a - b < DATA_START {
                        return core::ptr::null_mut();
                    }
                    let g = granule(a);
                    // A pointer to the header (including its first word)
                    // needs neither the backwards nor the end bitmap walk.
                    let s = if bm_get(b, OFF_START_BM, g) {
                        g
                    } else {
                        let Some(s) = find_start_before(b, g) else { return core::ptr::null_mut() };
                        if find_end(b, s) < g {
                            return core::ptr::null_mut();
                        }
                        s
                    };
                    let p = (b + s * GRANULE) as *mut Header;
                    // No block is evacuated in a young cycle. Retired
                    // buffers (which do need pins) are large allocations
                    // and still take the general path below.
                    if (*p).flags & GC_MARK == 0 {
                        self.mark(p);
                    }
                    return p;
                }
                // Only large objects are possible here. Repeating the page
                // probe and binary search through Index::find is unnecessary.
                if PAUSE_LIMIT_NS.load(Ordering::Relaxed) != 0 {
                    STACK_DIAG[4].fetch_add(1, Ordering::Relaxed);
                }
                let (lo, hi, obj) = self.large_interval;
                let addr = if a >= lo && a < hi { obj } else { self.lookup_large(a) };
                if addr == 0 {
                    return core::ptr::null_mut();
                }
                let p = addr as *mut Header;
                if (*p).flags & GC_PINNED == 0 {
                    (*p).flags |= GC_PINNED;
                    self.pinned.push(p);
                }
                self.mark(p);
                return p;
            }
            // inline prefilter: most stack words are not in any heap granule
            if !(*self.idx).pages.contains(word as usize >> crate::heap::PAGE_SHIFT) {
                return core::ptr::null_mut();
            }
            // (pause-log diagnostic only: a locked RMW per candidate word)
            if PAUSE_LIMIT_NS.load(Ordering::Relaxed) != 0 {
                STACK_DIAG[4].fetch_add(1, Ordering::Relaxed);
            }
            if self.young && self.verify.is_none() && !self.evac && old_block_word(&*self.idx, word as usize) {
                return core::ptr::null_mut();
            }
            if let Some(p) = (*self.idx).find(word as usize, true) {
                if self.verify.is_some() {
                    if is_fwd(p) {
                        // a conservative root refers to a moved object
                        self.fwd_refs.push((p as usize, 1));
                        return p;
                    }
                } else if (*p).flags & GC_PINNED == 0 {
                    (*p).flags |= GC_PINNED;
                    self.pinned.push(p);
                }
                self.mark(p);
                return p;
            }
        }
        core::ptr::null_mut()
    }
    #[inline(never)]
    unsafe fn lookup_large(&mut self, a: usize) -> usize {
        let large = &(*self.idx).large;
        let mut lo = 0;
        if let Some((&p, &size)) = large.range(..=a).next_back() {
            lo = p + size;
            if a < lo {
                self.large_interval = (p, lo, p);
                return p;
            }
        }
        let hi = large.range(a..).next().map_or(usize::MAX, |(&p, _)| p);
        self.large_interval = (lo, hi, 0);
        0
    }
    /// A precise reference to a frame-allocated object (`FL_STACK`: lives in
    /// a native frame or a fiber stack): never marked, swept, moved or
    /// remembered (it never has `GC_MARK`, so every write barrier with it
    /// as owner is a no-op); its fields are roots, traced once per root
    /// scan. A heap object referring to one is an escape bug (`escapes`).
    #[cold]
    #[inline(never)]
    unsafe fn stack_obj(&mut self, p: *mut Header) {
        let c = self.cur;
        if !c.is_null() && (*c).flags & crate::FL_STACK == 0 && (self.verify.is_some() || CHECK.load(Ordering::Relaxed)) {
            self.escapes.push((p as usize, c as usize));
            if self.verify.is_none() {
                report_escapes(self, "check");
            }
        }
        if self.stack_objs.insert(p as usize) {
            self.stack.push(p);
        }
    }
    #[inline(always)]
    unsafe fn mark(&mut self, p: *mut Header) {
        if self.conc {
            return self.mark_conc(p);
        }
        if (*p).flags & crate::FL_STACK != 0 {
            return self.stack_obj(p);
        }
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
            // survivals so far: 0 (no GC_AGED), else 1 + the age bits
            // (`GC_AGE_MASK`); promoted once they reach `young_age` + 1
            let s = if f & GC_AGED == 0 { 0 } else { 1 + ((f & GC_AGE_MASK) >> GC_AGE_SHIFT) as u32 };
            let age = if self.keep_young {
                // Preserve the age while promotion is suspended. Incrementing
                // on every survival would overflow the two age bits.
                self.aging.push(p);
                GC_AGING | (f & (GC_AGED | GC_AGE_MASK))
            } else if self.young && !self.tenure && s < YOUNG_AGE.load(Ordering::Relaxed) && self.aging.len() < AGING_CAP_N.load(Ordering::Relaxed) {
                self.aging.push(p);
                GC_AGED | GC_AGING | if s == 0 { 0 } else { (s as u64) << GC_AGE_SHIFT }
            } else {
                0
            };
            let f = f & !GC_AGE_MASK;
            (*p).flags = f | GC_MARK | age;
            if age & GC_AGING == 0 && crate::allocstats::ON.load(Ordering::Relaxed) {
                crate::allocstats::promoted(p as usize);
            }
            if f & GC_LARGE == 0 {
                bm_set(block_of(p as usize), OFF_MARK_BM, granule(p as usize));
            } else if self.young {
                self.new_large.insert(p as usize);
                if age & GC_AGING != 0 {
                    self.large_aging.push(self.aging.len() - 1);
                }
            }
            self.stack.push(p);
        }
    }
    /// Concurrent marker: mark `p` (an exact object start) with atomic
    /// writes only (conc.rs); newly marked objects go to `stack`.
    #[inline]
    unsafe fn mark_conc(&mut self, p: *mut Header) {
        let f = core::ptr::read_volatile(&(*p).flags);
        if f & (GC_MARK | crate::FL_STACK) != 0 {
            return;
        }
        // allocated since marking started: possibly uninitialised, possibly
        // reached through a stale word: a pause marks it (conc.rs FRESH)
        let fresh = if f & GC_LARGE == 0 {
            let b = block_of(p as usize);
            let lm = *line_marks(b).add((p as usize - b) / LINE_SIZE);
            CONC_LM[(lm as usize).min(3)].fetch_add(1, Ordering::Relaxed);
            lm == crate::heap::LM_FRESH
        } else {
            crate::conc::is_fresh_large(p as usize)
        };
        if fresh {
            self.fresh.push(p);
            return;
        }
        if f & GC_LARGE == 0 {
            // bitmap first: a header mark always has its bitmap bit
            let (b, g) = (block_of(p as usize), granule(p as usize));
            let w = core::sync::atomic::AtomicU64::from_ptr((b + OFF_MARK_BM + (g >> 6) * 8) as *mut u64);
            w.fetch_or(1u64 << (g & 63), Ordering::AcqRel);
        }
        // byte 1 of the header holds the GC bits (GC_MARK = bit 0 of it)
        const M: u8 = (GC_MARK >> 8) as u8;
        let gb = core::sync::atomic::AtomicU8::from_ptr((p as *mut u8).add(1));
        if gb.fetch_or(M, Ordering::AcqRel) & M != 0 {
            return;
        }
        if conc_check_on() {
            lock(&CONC_SEEN).insert(p as usize, (f, core::ptr::read_volatile(&(*p).flags)));
        }
        self.stack.push(p);
    }
    /// Concurrent marker: `n` words at `a` that a trace hook is about to
    /// visit (read from an object a mutator may be changing: a new length
    /// with an old buffer): clamp them to the object holding `a`. None: `a`
    /// lies in no heap object; the object being traced is left to a pause.
    /// Also returns whether the words lie outside the object being traced
    /// (a buffer). A buffer allocated during marking (fresh): None, the
    /// object being traced is left to a pause (markers do not mark fresh
    /// objects, so no barrier records stores into it before a pause does).
    unsafe fn conc_clamp(&mut self, a: usize, n: usize) -> Option<(usize, bool)> {
        if n == 0 {
            return Some((0, false));
        }
        let Some(o) = (*self.idx).find(a, true) else {
            if !self.cur.is_null() {
                self.deferred.push(self.cur);
            }
            return None;
        };
        let large = (*o).flags & GC_LARGE != 0;
        let fresh = if large {
            crate::conc::is_fresh_large(o as usize)
        } else {
            let b = block_of(o as usize);
            *line_marks(b).add((o as usize - b) / LINE_SIZE) == crate::heap::LM_FRESH
        };
        if fresh && o != self.cur {
            if !self.cur.is_null() {
                self.deferred.push(self.cur);
            }
            return None;
        }
        let end = if large {
            o as usize + (*self.idx).large.get(&(o as usize)).copied().unwrap_or(0)
        } else {
            let b = block_of(o as usize);
            (b + (find_end(b, granule(o as usize)) + 1) * GRANULE).min(b + BLOCK_SIZE)
        };
        Some((n.min(end.saturating_sub(a) / 8), o != self.cur))
    }
    /// Trace grey objects until the stack is empty (true) or the budget is
    /// exhausted (false).
    unsafe fn drain(&mut self, b: &mut Budget, marked: &mut u64) -> bool {
        let tr = TRACE_NS.load(Ordering::Relaxed) != 0;
        loop {
            while let Some(p) = self.stack.pop() {
                *marked += 1;
                self.cur = p;
                if tr {
                    let t = Instant::now();
                    trace_obj(p, self);
                    let ns = t.elapsed().as_nanos() as u64;
                    if ns > 100_000 {
                        eprintln!("JDGC trace   slow trace_obj {:p} kind={} {:.3}ms work={} large={}", p, (*p).kind_bits(), ns as f64 / 1e6, self.work, (*p).flags & GC_LARGE != 0);
                    }
                } else {
                    trace_obj(p, self);
                }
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
            // gcx4: a chunk without a single heap word (nil/fixnum-filled
            // array buffers: bench/micro/array_sparse.rb scanned 28M such
            // words at ~2 ns each) is skipped by one branch-free pass.
            if !self.conc && range_fast_on() {
                let mut heap_words = 0usize;
                for i in 0..k {
                    heap_words += Value(*(p as *const u64).add(i)).is_heap() as usize;
                }
                if heap_words == 0 {
                    if b.spend(1 + k / 64) {
                        return self.stack.is_empty() && self.ranges.is_empty();
                    }
                    continue;
                }
            }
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
            // always (see `visit_slice_carded`)
            if dirty {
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
    if check_large_on() {
        lock(&DBG_REM).2.insert(e);
    }
    if TRACE_NS.load(Ordering::Relaxed) != 0 {
        let t = Instant::now();
        rescan_entry_inner(v, e);
        let ns = t.elapsed().as_nanos() as u64;
        if ns > TRACE_NS.load(Ordering::Relaxed) / 4 {
            let p = (e & !1) as *mut Header;
            let sz = (*v.idx).large.get(&(e & !1)).copied().unwrap_or(0);
            // first data word (a buffer pointer for Array/Hash): its holder's state
            let d = *(((e & !1) + jdruby_abi::ARY_PTR_OFFSET) as *const usize);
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
        if v.young && (*p).flags & (GC_MARK | crate::FL_STACK) == 0 {
            // gcx5: a young, unmarked object in a remembered set: a survivor
            // that was remembered before its header lost the marks of the
            // previous collection (`unage_lazy_on`). The entry is dropped:
            // a white young object needs none (if this collection reaches
            // it, it is traced in full; stores into it once it is black are
            // remembered again), tracing it as an old holder would record
            // it for the next collection (`Visitor::rem`) although this one
            // may free it, and marking it (tried) made request-scoped
            // holders that had died meanwhile roots, with all they held:
            // the mark phase took 417-437 instead of 245-250 ms per Rails run.
            REM_YOUNG.fetch_add(1, Ordering::Relaxed);
            return;
        }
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
    if watched(o) {
        let nz: Vec<(usize, u8)> = (from..n).filter(|&c| *cards.add(c) != 0).map(|c| (c, *cards.add(c))).collect();
        wlog(format!("JDGC watch scan_cards from={from} tag={tag} young={} flags={:#x} nonzero={:?}", v.young, (*p).flags & 0xffff, nz));
    }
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
    let hi = lo.saturating_add(SNAP_BYTES).min(base).max(lo);
    let mut g = lock(&SELF_SNAP);
    // Keep the allocation and copy straight into the initialized slots.
    // Reading the source word by word remains volatile as for a live scan.
    g.2.resize((hi - lo) / 8, 0);
    for (i, slot) in g.2.iter_mut().enumerate() {
        *slot = core::ptr::read_volatile((lo + i * 8) as *const u64);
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

/// Conservative stack words scanned (thread stacks + coroutine ranges) and
/// thread-stack scans, for `JDRUBY_GC_STATS` (perf1's counter request).
pub(crate) static STACK_WORDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(crate) static STACK_SCANS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Conservative words skipped by young collections because they point into
/// a block without young objects (`old_block_word`).
pub(crate) static OLD_BLOCK_SKIPS: AtomicU64 = AtomicU64::new(0);

/// Young collections: `a` lies in a block whose young flag is clear (no
/// allocation since its last sweep and no aged objects), so whatever object
/// it hits is old: a young collection neither marks it (already marked) nor
/// needs to pin it (young collections move nothing; pins are dropped at the
/// start of the next collection and every full cycle pins from its own
/// scans; the only young-collection use of pins, retired buffers, concerns
/// large objects, which are not in blocks). Saves `Index::find`'s start
/// bitmap search for the many stack words that point to old objects
/// (Rails: 40k words per scan). `JDRUBY_GC_OLD_BLOCK_SKIP=0` disables it.
#[inline]
unsafe fn old_block_word(idx: &Index, a: usize) -> bool {
    if !old_block_skip_on() || !idx.pages.contains(a >> crate::heap::PAGE_SHIFT) || idx.chunk_of(a).is_none() {
        return false;
    }
    let b = block_of(a);
    if *young(b) != 0 {
        return false;
    }
    OLD_BLOCK_SKIPS.fetch_add(1, Ordering::Relaxed);
    true
}
/// Entries of `Visitor::ck`.
const CK_N: usize = 64;
/// `JDRUBY_GC_CHUNK_CACHE=0`: conservative words always take the general
/// lookup path (`Visitor::visit_conservative_ptr`).
fn chunk_cache_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_CHUNK_CACHE").map_or(true, |v| v != "0"))
}
impl Drop for Visitor {
    fn drop(&mut self) {
        if self.old_skips != 0 {
            OLD_BLOCK_SKIPS.fetch_add(self.old_skips, Ordering::Relaxed);
        }
    }
}
fn old_block_skip_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::young_roots_switch("JDRUBY_GC_OLD_BLOCK_SKIP"))
}

/// Dead ranges of `r`'s native stack from the registered `StackSkipFn`.
unsafe fn stack_skips(r: *mut ThreadRec) -> Vec<(usize, usize)> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let f = crate::STACK_SKIP_FN.load(Ordering::Acquire);
    let mut out = Vec::new();
    if f == 0 || (*r).th.is_null() || !*ON.get_or_init(|| std::env::var("JDRUBY_GC_STACK_SKIP").map_or(true, |v| v != "0")) {
        return out;
    }
    let f: crate::StackSkipFn = std::mem::transmute(f);
    f((*r).th as *const _, &mut out);
    out
}

unsafe fn scan_thread(r: *mut ThreadRec, v: &mut Visitor) {
    let base = (*r).stack_base & !7;
    let mut a = (*r).sp & !7;
    STACK_SCANS.fetch_add(1, Ordering::Relaxed);
    STACK_WORDS.fetch_add((base.saturating_sub(a) / 8) as u64, Ordering::Relaxed);
    {
        let g = lock(&SELF_SNAP);
        if g.0 == r as usize {
            let copy = g.2.as_ptr_range();
            scan_words(v, copy.start as usize, copy.end as usize);
            a = g.1;
        }
    }
    let t0 = Instant::now();
    let p0 = v.pinned.len();
    if v.is_young() && (*r).state.load(Ordering::Acquire) == crate::thread::BLOCKING {
        // blocked since `enter_blocking`: its stack above `sp` is that of a
        // suspended context (see `scan_range`), keyed by the record
        scan_range(v, r as usize | 1, a, base, (*r).block_seq.load(Ordering::Relaxed));
    } else {
        let mut skips = stack_skips(r);
        if skips.is_empty() && v.is_young() && v.epoch != 0 && v.verify.is_none() && !v.evac && stack_delta_on() {
            scan_words_delta(v, r as usize | 2, a, base, None);
        } else if skips.is_empty() {
            scan_words(v, a, base);
        } else {
            skips.sort_unstable();
            let mut lo = a;
            for &(s, e) in skips.iter() {
                // shrink to whole words inside the range: never skip a word
                // the callback did not fully name
                let (s, e) = (((s + 7) & !7).max(lo), (e & !7).min(base));
                if s >= e {
                    continue;
                }
                scan_words(v, lo, s);
                lo = e;
            }
            if lo < base {
                scan_words(v, lo, base);
            }
        }
    }
    for &w in (*r).regs.iter() {
        v.visit_conservative(w);
    }
    let t1 = Instant::now();
    let th = (*r).th;
    let mut n = 0;
    if !th.is_null() {
        v.visit_conservative((*th).pending.0);
        let mut f = (*th).frame;
        while !f.is_null() && n < (1 << 20) {
            for w in [(*f).self_, (*f).data, (*f).blk, (*f).env, (*f).specials] {
                v.visit_conservative(w.0);
            }
            f = (*f).prev;
            n += 1;
        }
    }
    STACK_DIAG[0].fetch_add((t1 - t0).as_nanos() as u64, Ordering::Relaxed);
    STACK_DIAG[1].fetch_add(t1.elapsed().as_nanos() as u64, Ordering::Relaxed);
    STACK_DIAG[2].fetch_add(n as u64, Ordering::Relaxed);
    STACK_DIAG[3].fetch_add(v.pinned.len().saturating_sub(p0) as u64, Ordering::Relaxed);
}
/// Diagnostics (pause log): ns in stack words, ns in interpreter frames,
/// frames walked, objects newly pinned, conservative words in heap granules,
/// suspended ranges visited, ranges scanned word by word, their words.
pub(crate) static STACK_DIAG: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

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

fn aged_flag_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_AGED_FLAG").map_or(true, |v| v != "0"))
}

/// Kill switch for the finalizable-line filter: JDRUBY_GC_FIN_LINES=0.
fn fin_lines_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_FIN_LINES").map_or(true, |v| v != "0"))
}

/// gcx2: the sweep's finalizer pass reads the header of every dead
/// finalizable object, one cache miss each (34% of `sweep_one` on Rails).
/// Prefetch the dead finalizable objects of word `wi` (the next one) while
/// the current word is processed. Hint only: no effect on results.
#[inline(always)]
unsafe fn prefetch_fin_dead(b: usize, wi: usize) {
    #[cfg(target_arch = "x86_64")]
    if wi < BLOCK_SIZE / GRANULE / 64 {
        let s = *((b + OFF_START_BM + wi * 8) as *const u64);
        let m = *((b + OFF_MARK_BM + wi * 8) as *const u64);
        let mut w = s & !m & fin_granule_mask(b, wi);
        while w != 0 {
            let g = wi * 64 + w.trailing_zeros() as usize;
            w &= w - 1;
            core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>((b + g * GRANULE) as *const i8);
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = (b, wi);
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
unsafe fn sweep_block(b: usize, hdr: bool, forwarded: bool) -> (usize, u64, u64, bool) {
    let lm = line_marks(b);
    // recomputed from the live objects below (old ones keep their mark bits)
    core::ptr::write_bytes(lm.add(META_LINES), 0, USABLE_LINES);
    let (mut freed, mut fin) = (0u64, 0u64);
    let has_fin = *fin_flag(b) != 0;
    let mut any_live = false;
    let mut young_live = false;
    let mut live_g = 0usize;
    let mut counts = [0u16; SIZE_CLASSES];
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
            if forwarded {
                // Evacuation leaves the source start for slot fixups and
                // weak processing. The destination is the same logical
                // allocation, so reclaiming its old copy is not a death.
                let mut w = dead;
                while w != 0 {
                    let g = wi * 64 + w.trailing_zeros() as usize;
                    w &= w - 1;
                    freed -= u64::from(is_fwd((b + g * GRANULE) as *mut Header));
                }
            }
            if has_fin {
                // only dead objects starting in finalizable lines (rt24)
                prefetch_fin_dead(b, wi + 1);
                let mut w = if fin_lines_on() { dead & fin_granule_mask(b, wi) } else { dead };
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
            counts[size_class(e + 1 - g)] += 1;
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
    *size_counts(b) = counts;
    let mut free = 0;
    for l in META_LINES..LINES {
        if *lm.add(l) == 0 {
            free += 1;
        }
    }
    (free, freed, fin, young_live)
}

pub static YSWEEP_FAST: AtomicU64 = AtomicU64::new(0);
pub static YSWEEP_FULL: AtomicU64 = AtomicU64::new(0);
pub static YSWEEP_REDO: AtomicU64 = AtomicU64::new(0);

/// gcx2 young sweep mode: `JDRUBY_GC_YSWEEP` 0 = off (always `sweep_block`),
/// 1 = on (default), 2 = on + check every result against a full recompute.
fn ysweep_mode() -> u8 {
    static M: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *M.get_or_init(|| std::env::var("JDRUBY_GC_YSWEEP").ok().and_then(|v| v.parse().ok()).unwrap_or(1))
}

/// Mark the lines of the live object starting at granule `g`; returns its
/// size in granules.
#[inline(always)]
unsafe fn mark_obj_lines(b: usize, lm: *mut u8, g: usize) -> usize {
    let e = find_end(b, g);
    for l in (g * GRANULE / LINE_SIZE)..=(e * GRANULE / LINE_SIZE) {
        *lm.add(l) = 1;
    }
    e + 1 - g
}

/// **Young sweep that only touches young lines** (gcx2). `sweep_block`
/// recomputes every line mark from every live object, so a young sweep of a
/// block that is mostly old objects costs O(old objects) although none of
/// them can have died. Here the line marks of the previous sweep are kept:
///
/// * Objects allocated since the block's last sweep lie entirely in lines
///   that were unmarked then (holes are whole unmarked lines; `LM_FRESH`
///   lines count as unmarked). Survivors among them (start & mark, in such a
///   line) get their lines marked; dead ones lose their start bit word-wise.
/// * Every other live object keeps its lines. The only objects in marked
///   lines that can die in a young collection are aged survivors of the
///   previous one (start without mark there): their lines are recomputed
///   locally from the live objects that overlap them (`redo`).
///
/// Not used when survivor headers must be read (`hdr`: full sweep, or the
/// block got an aging survivor in this collection). Returns what
/// `sweep_block` returns, with `live_bytes` updated incrementally.
unsafe fn sweep_block_young(b: usize) -> (usize, u64, u64, bool) {
    let lm = line_marks(b);
    // young lines as of the last sweep: bit l set <=> line l was not marked
    let mut yl = [0u64; LINES / 64];
    for l in META_LINES..LINES {
        if *lm.add(l) != 1 {
            *lm.add(l) = 0;
            yl[l >> 6] |= 1u64 << (l & 63);
        }
    }
    let (mut freed, mut fin) = (0u64, 0u64);
    let has_fin = *fin_flag(b) != 0;
    let mut any_live = false;
    let mut add_g = 0usize;
    let mut sub_g = 0usize;
    // (first line, last line) of dead objects in marked lines
    let mut redo: [(u16, u16); 16] = [(0, 0); 16];
    let mut n_redo = 0usize;
    let mut overflow = false;
    for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
        let sp = (b + OFF_START_BM + wi * 8) as *mut u64;
        let s = *sp;
        if s == 0 {
            continue;
        }
        let m = *((b + OFF_MARK_BM + wi * 8) as *const u64);
        // granule mask of this word's young lines (4 lines per word)
        let lb = (yl[wi >> 4] >> ((wi & 15) * 4)) & 0xf;
        let mut ym = 0u64;
        for i in 0..4 {
            if lb & (1 << i) != 0 {
                ym |= 0xffffu64 << (i * 16);
            }
        }
        let dead = s & !m;
        if dead != 0 {
            freed += dead.count_ones() as u64;
            let mut w = dead;
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                (*size_counts(b))[size_class(find_end(b, g) + 1 - g)] -= 1;
            }
            if has_fin {
                prefetch_fin_dead(b, wi + 1);
                let mut w = if fin_lines_on() { dead & fin_granule_mask(b, wi) } else { dead };
                while w != 0 {
                    let g = wi * 64 + w.trailing_zeros() as usize;
                    w &= w - 1;
                    if finalize((b + g * GRANULE) as *mut Header) {
                        fin += 1;
                    }
                }
            }
            // dead objects in marked lines (aged survivors that died): their
            // end bits are still exact (they were live at the last sweep)
            let mut w = dead & !ym;
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                let e = find_end(b, g);
                sub_g += e + 1 - g;
                if n_redo < redo.len() {
                    redo[n_redo] = ((g * GRANULE / LINE_SIZE) as u16, (e * GRANULE / LINE_SIZE) as u16);
                    n_redo += 1;
                } else {
                    overflow = true;
                }
            }
            *sp = s & m;
        }
        let live = s & m;
        any_live |= live != 0;
        let mut w = live & ym;
        while w != 0 {
            let g = wi * 64 + w.trailing_zeros() as usize;
            w &= w - 1;
            add_g += mark_obj_lines(b, lm, g);
        }
    }
    if overflow {
        // many dead aged objects: recompute the whole block (start bits are
        // already final)
        YSWEEP_REDO.fetch_add(1, Ordering::Relaxed);
        core::ptr::write_bytes(lm.add(META_LINES), 0, USABLE_LINES);
        let mut live_g = 0usize;
        for_each_start(b, |g| live_g += mark_obj_lines(b, lm, g));
        *live_bytes(b) = (live_g * GRANULE) as u32;
    } else {
        if n_redo != 0 {
            YSWEEP_REDO.fetch_add(1, Ordering::Relaxed);
            for &(l0, l1) in &redo[..n_redo] {
                for l in l0 as usize..=l1 as usize {
                    *lm.add(l) = 0;
                }
            }
            for &(l0, l1) in &redo[..n_redo] {
                let g0 = l0 as usize * (LINE_SIZE / GRANULE);
                let g1 = (l1 as usize + 1) * (LINE_SIZE / GRANULE); // exclusive
                // a live object that starts before the range and reaches it
                if g0 > DATA_START / GRANULE {
                    if let Some(p) = find_start_before(b, g0 - 1) {
                        if find_end(b, p) >= g0 {
                            mark_obj_lines(b, lm, p);
                        }
                    }
                }
                // live objects that start inside the range
                let mut wi = g0 >> 6;
                while wi * 64 < g1 {
                    let mut w = *((b + OFF_START_BM + wi * 8) as *const u64);
                    if wi == g0 >> 6 {
                        w &= !0u64 << (g0 & 63);
                    }
                    while w != 0 {
                        let g = wi * 64 + w.trailing_zeros() as usize;
                        w &= w - 1;
                        if g >= g1 {
                            break;
                        }
                        mark_obj_lines(b, lm, g);
                    }
                    wi += 1;
                }
            }
        }
        *live_bytes(b) = ((*live_bytes(b) as usize / GRANULE + add_g).saturating_sub(sub_g) * GRANULE) as u32;
    }
    if !any_live {
        *fin_flag(b) = 0;
    }
    let mut free = 0;
    for l in META_LINES..LINES {
        if *lm.add(l) == 0 {
            free += 1;
        }
    }
    if ysweep_mode() == 2 {
        // reference: line marks recomputed from every live object
        let mut r = [0u8; LINES];
        let mut live_g = 0usize;
        for_each_start(b, |g| live_g += mark_obj_lines(b, r.as_mut_ptr(), g));
        for l in META_LINES..LINES {
            if r[l] != *lm.add(l) {
                eprintln!("JDGC ysweep check: block {b:#x} line {l}: fast={} ref={} (redo={n_redo} overflow={overflow})", *lm.add(l), r[l]);
                std::process::abort();
            }
        }
        if live_g * GRANULE != *live_bytes(b) as usize {
            eprintln!("JDGC ysweep check: block {b:#x} live_bytes fast={} ref={}", *live_bytes(b), live_g * GRANULE);
            std::process::abort();
        }
    }
    (free, freed, fin, false)
}

/// Sweep one pending block and put it on the right list.
unsafe fn sweep_one(h: &mut Heap, b: usize) {
    let old_fl = *free_lines(b) as isize;
    let before = *size_counts(b);
    let prev_live = *live_bytes(b) as usize;
    // rt24: an aging sweep reads survivor headers only in blocks that got an
    // aging survivor (`aged_flag`, set by young_finish); kill
    // JDRUBY_GC_AGED_FLAG=0
    // A non-moving full mark promotes every survivor. Its bitmap already
    // records all the information the sweep needs. Avoid touching live
    // headers again while the program is writing to them.
    let hdr = h.sweep_aged && (h.sweep_full || *aged_flag(b) != 0 || !aged_flag_on());
    if h.sweep_full || hdr {
        *aged_flag(b) = 0;
    }
    let (fl, fr, fi, young_live) = if !h.sweep_full && !hdr && ysweep_mode() != 0 && h.cfg.young_age <= 1 {
        YSWEEP_FAST.fetch_add(1, Ordering::Relaxed);
        sweep_block_young(b)
    } else {
        YSWEEP_FULL.fetch_add(1, Ordering::Relaxed);
        sweep_block(b, hdr, h.sweep_full && h.sweep_aged)
    };
    if h.sweep_full {
        // bytes this full sweep freed in the block (live at its previous
        // sweep, dead now): the old-space garbage of the cycle
        h.full_freed += prev_live.saturating_sub(*live_bytes(b) as usize);
    }
    *free_lines(b) = fl as u32;
    h.used_lines += old_fl - fl as isize;
    *young(b) = 0;
    if young_live {
        *young(b) = 1;
        h.young_blocks.push(b);
    }
    h.stats.freed_objects += fr;
    if fr != 0 {
        let after = *size_counts(b);
        for i in 0..SIZE_CLASSES {
            h.freed_by_size[i] += u64::from(before[i] - after[i]);
        }
    }
    h.stats.finalized_objects += fi;
    h.sweep_live_lines += USABLE_LINES - fl;
    if fl == USABLE_LINES {
        *list_state(b) = LS_FREE;
        h.free.push(b);
    } else if fl >= crate::heap::dense_lines().max(1) {
        *list_state(b) = LS_RECYCLABLE;
        h.recyclable.push(b);
    } else if fl > 0 {
        *list_state(b) = LS_DENSE;
        h.dense.push(b);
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
        h.freed_by_size[SIZE_CLASSES - 1] += 1;
        let mut idx = crate::heap::index_write();
        let sz = idx.remove_large(p).unwrap_or(0);
        drop(idx);
        h.large_bytes -= sz;
        h.full_freed += sz;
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
    crate::profile::sweep(h, PH_LAZY_SWEEP, t.elapsed().as_nanos() as u64);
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

/// fork(2) safety (crash1): a helper holding the heap lock at the moment of
/// fork leaves it locked forever in the child (which has no helper threads),
/// so the child's first slow allocation deadlocks. The prepare handler sets
/// `FORKING` and waits until no helper is inside a heap-locked batch
/// (`SWEEP_BUSY`); helpers start no batch while `FORKING`. The child runs
/// without helpers (`SWEEPERS` = 0: the allocator sweeps, `wake_sweepers`
/// never touches `SWEEP_GEN`, which a helper may have held at fork time).
static FORKING: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static SWEEP_BUSY: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
#[cfg(unix)]
extern "C" fn fork_prepare() {
    FORKING.store(true, Ordering::SeqCst);
    while SWEEP_BUSY.load(Ordering::SeqCst) != 0 {
        std::thread::yield_now();
    }
}
#[cfg(unix)]
extern "C" fn fork_parent() {
    FORKING.store(false, Ordering::SeqCst);
}
#[cfg(unix)]
extern "C" fn fork_child() {
    SWEEPERS.store(0, Ordering::SeqCst);
    crate::heap::MUTATOR_WAITERS.store(0, Ordering::Release);
    SWEEP_BUSY.store(0, Ordering::SeqCst);
    FORKING.store(false, Ordering::SeqCst);
}
#[cfg(unix)]
pub(crate) fn register_fork_handlers() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // kill switch (regression test only): JDRUBY_GC_FORK_SAFE=0
        if std::env::var("JDRUBY_GC_FORK_SAFE").as_deref() == Ok("0") {
            return;
        }
        extern "C" {
            fn pthread_atfork(p: Option<extern "C" fn()>, a: Option<extern "C" fn()>, c: Option<extern "C" fn()>) -> i32;
        }
        unsafe { pthread_atfork(Some(fork_prepare), Some(fork_parent), Some(fork_child)) };
    });
}

/// Debug knob for the fork regression test (bench/crash1_fork_sweep.rb):
/// JDRUBY_GC_SWEEP_HOLD_US=n makes a helper hold the heap lock n us per
/// batch, so a fork almost always lands inside a batch.
fn sweep_hold_us() -> u64 {
    static T: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_GC_SWEEP_HOLD_US").ok().and_then(|s| s.parse().ok()).unwrap_or(0))
}

/// rt25 idle trim: the sweeper wakes every `IDLE_TICK`; after
/// `idle_ticks()` ticks in a row without a collection (and without a pending
/// sweep) it returns the pages of every free block beyond `IDLE_RESERVE` to
/// the OS: an idle server does not keep a whole young space of free blocks
/// resident (they are kept while collections run, `trim_free`).
/// `JDRUBY_GC_IDLE_TRIM=0` disables it; `JDRUBY_GC_IDLE_TICKS=n` (default 3).
const IDLE_TICK: std::time::Duration = std::time::Duration::from_millis(500);
const IDLE_RESERVE: usize = 1 << 20;
fn idle_trim_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_IDLE_TRIM").map_or(true, |v| v != "0"))
}
fn idle_ticks() -> u32 {
    static N: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("JDRUBY_GC_IDLE_TICKS").ok().and_then(|s| s.parse().ok()).unwrap_or(3).max(1))
}
pub static IDLE_RELEASED: AtomicU64 = AtomicU64::new(0);
#[derive(Default)]
struct IdleTrim {
    last_gc: u64,
    quiet: u32,
    done_at: u64,
}
impl IdleTrim {
    fn tick(&mut self) {
        if !idle_trim_on() {
            return;
        }
        SWEEP_BUSY.fetch_add(1, Ordering::SeqCst);
        if !FORKING.load(Ordering::SeqCst) {
            if let Ok(mut h) = crate::heap::HEAP.try_lock() {
                let n = h.gc_count;
                if n != self.last_gc || h.in_gc || !h.sweep.is_empty() || !matches!(h.cycle, Cycle::Idle) {
                    self.last_gc = n;
                    self.quiet = 0;
                } else {
                    self.quiet += 1;
                    if self.quiet >= idle_ticks() && self.done_at != n.wrapping_add(1) {
                        self.done_at = n.wrapping_add(1);
                        unsafe { idle_release(&mut h) };
                    }
                }
            }
        }
        SWEEP_BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}
/// Release every free block below the hot `IDLE_RESERVE` at the top of
/// the free stack (heap lock held, no collection running).
unsafe fn idle_release(h: &mut Heap) {
    let keep = IDLE_RESERVE / BLOCK_SIZE;
    let n = h.free.len();
    let mut kept = 0;
    let mut rel = 0u64;
    for i in (0..n).rev() {
        let b = h.free[i];
        if *list_state(b) != LS_FREE {
            continue;
        }
        if kept < keep {
            kept += 1;
            continue;
        }
        if *released_flag(b) != 2 && crate::heap::release_block(b) {
            *released_flag(b) = 2;
            h.stats.released_blocks += 1;
            rel += 1;
        }
    }
    IDLE_RELEASED.fetch_add(rel, Ordering::Relaxed);
}

fn sweeper_loop() {
    let mut seen = 0u64;
    let mut idle = IdleTrim::default();
    loop {
        {
            let mut g = lock(&SWEEP_GEN);
            while *g == seen {
                let (g2, to) = SWEEP_CV.wait_timeout(g, IDLE_TICK).unwrap_or_else(|e| e.into_inner());
                g = g2;
                if to.timed_out() && *g == seen {
                    drop(g);
                    if !FORKING.load(Ordering::SeqCst) {
                        idle.tick();
                    }
                    g = lock(&SWEEP_GEN);
                }
            }
            seen = *g;
        }
        loop {
            SWEEP_BUSY.fetch_add(1, Ordering::SeqCst);
            if FORKING.load(Ordering::SeqCst) {
                SWEEP_BUSY.fetch_sub(1, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_micros(200));
                continue;
            }
            let n = {
                let mut h = lock(&crate::heap::HEAP);
                let n = unsafe { sweep_batch_bg(&mut h) };
                if n != 0 && sweep_hold_us() != 0 {
                    std::thread::sleep(std::time::Duration::from_micros(sweep_hold_us()));
                }
                n
            };
            SWEEP_BUSY.fetch_sub(1, Ordering::SeqCst);
            if n == 0 {
                break;
            }
            // Mutex handoff is not guaranteed. A busy helper used to get
            // the lock back for thousands of blocks before the mutator ran.
            if crate::heap::MUTATOR_WAITERS.load(Ordering::Acquire) != 0 {
                std::thread::sleep(std::time::Duration::from_micros(20));
            } else {
                std::thread::yield_now();
            }
        }
    }
}

/// rt25: a helper also sweeps a block that may hold finalizable objects
/// (`fin_flag`) when no dead object starts in one of its finalizable lines
/// (then `sweep_block` calls no finalizer). Rails: nearly every block has
/// `fin_flag`, so helpers swept almost nothing (bg_sweep 4 ms vs lazy_sweep
/// 1.5 s on the mutators per run). `JDRUBY_GC_BG_FIN=0` restores the skip.
fn bg_fin_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_BG_FIN").map_or(true, |v| v != "0") && fin_lines_on())
}
pub(crate) static BG_FIN_SKIPS: AtomicU64 = AtomicU64::new(0);
pub(crate) static BG_SWEPT: AtomicU64 = AtomicU64::new(0);
/// A dead object starts in a finalizable line of pending block `b`.
unsafe fn dead_finalizable(b: usize) -> bool {
    for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
        let s = *((b + OFF_START_BM + wi * 8) as *const u64);
        if s == 0 {
            continue;
        }
        let m = *((b + OFF_MARK_BM + wi * 8) as *const u64);
        if s & !m & fin_granule_mask(b, wi) != 0 {
            return true;
        }
    }
    false
}

/// One helper batch (heap lock held): up to 16 pending blocks that need no
/// finalizer call. Returns the number swept.
pub(crate) unsafe fn sweep_batch_bg(h: &mut Heap) -> usize {
    let t = Instant::now();
    let mut n = 0;
    let mut i = h.sweep.len();
    let mut looked = 0;
    while i > 0 && n < 16 && looked < 64 {
        i -= 1;
        looked += 1;
        let b = h.sweep[i];
        if *fin_flag(b) != 0 && (!bg_fin_on() || dead_finalizable(b)) {
            BG_FIN_SKIPS.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        h.sweep.swap_remove(i);
        sweep_one(h, b);
        n += 1;
        if crate::heap::MUTATOR_WAITERS.load(Ordering::Acquire) != 0 || (n % 4 == 0 && t.elapsed().as_micros() >= 40) {
            break;
        }
    }
    if n != 0 {
        // An idle helper can wake after a synchronous sweep has completed.
        // Never charge a subsequent empty poll to that collection.
        crate::profile::sweep(h, PH_BG_SWEEP, t.elapsed().as_nanos() as u64);
    }
    BG_SWEPT.fetch_add(n as u64, Ordering::Relaxed);
    if n != 0 && h.sweep.is_empty() && h.sweep_large.is_empty() {
        sweep_done(h);
    }
    n
}

/// Sweep one pending block taken by the allocator (`acquire_block`).
pub unsafe fn sweep_block_now(h: &mut Heap, b: usize) {
    let t = Instant::now();
    sweep_one(h, b);
    crate::profile::sweep(h, PH_LAZY_SWEEP, t.elapsed().as_nanos() as u64);
    if h.sweep.is_empty() && h.sweep_large.is_empty() {
        sweep_done(h);
    }
}

/// Every pending block is swept: pacing after a full cycle, page release.
/// gcx2 `JDRUBY_GC_UNAGE` (default on; 0 = the sweep reads survivor headers
/// in blocks with an aging survivor, as before): aged survivors are kept in
/// `Heap::aged_pending` and made young again here, after the sweep.
pub(crate) fn unage_list_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_UNAGE").map_or(true, |v| v != "0"))
}
pub static UNAGED: AtomicU64 = AtomicU64::new(0);

/// gcx5 `JDRUBY_GC_UNAGE_LAZY` (default on, needs `JDRUBY_GC_UNAGE`; 0 = the
/// terminating pause of a young collection writes the header of every small
/// aging survivor, 0.3-0.5 ms for 20k survivors on Rails, nearly all cache
/// misses). On: that pause only hands the list to `Heap::aged_pending`; the
/// headers lose `GC_MARK | GC_AGING` afterwards, a chunk per allocation slow
/// path (`unage_headers`), and in any case before the next pause of any
/// collection (`pause_begin`) and before the bitmap pass (`unage_pending`).
///
/// Until then a survivor carries `GC_MARK | GC_AGING` with no collection
/// running: the state aging objects have between two pauses of an
/// incremental young collection, which every barrier already treats as
/// young when stored (`write_barrier`: `GC_MARK` without `GC_AGING` is old)
/// and as black when stored INTO (it is remembered). The lazy sweep reads
/// the mark bitmap, not headers. A survivor that was remembered in that
/// window (`GC_REM`: it received a young reference and sits in a remembered
/// set) becomes young like the others and loses the bit (a full cycle
/// clears header bits only of objects with a mark bitmap bit, and the
/// verifier checks that); its entry stays in the remembered set, and the
/// next young collection drops the entry when it meets it
/// (`rescan_entry_inner`: a white young object needs none). (Promoting
/// it instead was tried first: 20 such holders per collection on Rails,
/// request-scoped and soon dead, kept their young subtrees alive long
/// enough to be promoted too: 359k vs 36k promoted objects per run, 5 full
/// cycles instead of 1, peak RSS 269 vs 208 MB.)
pub(crate) fn unage_lazy_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| unage_list_on() && std::env::var("JDRUBY_GC_UNAGE_LAZY").map_or(true, |v| v != "0"))
}
/// Survivors unaged outside a pause / of those, remembered in the window.
pub static UNAGED_LAZY: AtomicU64 = AtomicU64::new(0);
/// Header passes that were not done chunk by chunk: forced by the bitmap
/// pass (`unage_pending`) / by a pause (`pause_begin`).
pub static UNAGED_FORCED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
pub static UNAGED_PROMOTED: AtomicU64 = AtomicU64::new(0);
/// Young objects met in a remembered set by a young collection
/// (`rescan_entry_inner`).
pub static REM_YOUNG: AtomicU64 = AtomicU64::new(0);

/// Header pass of `unage_lazy_on` over at most `max` entries of
/// `Heap::aged_pending` from `Heap::aged_hdr` on. Heap lock held; Ruby code
/// (the only writer of barriers) is either this thread or stopped.
pub(crate) unsafe fn unage_headers(h: &mut Heap, max: usize) {
    let n = h.aged_pending.len();
    let mut i = h.aged_hdr;
    if i >= n {
        return;
    }
    let end = n.min(i.saturating_add(max));
    let list = h.aged_pending.as_ptr();
    let mut promoted = 0u64;
    while i < end {
        #[cfg(target_arch = "x86_64")]
        if i + 12 < n {
            core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(*list.add(i + 12) as *const i8);
        }
        let p = *list.add(i) as *mut Header;
        i += 1;
        let a = AtomicU64::from_ptr(&mut (*p).flags);
        let mut f = a.load(Ordering::Relaxed);
        // (an entry without GC_AGING was unaged in the pause, or made old
        // meanwhile: `adopt_buffer`)
        while f & GC_AGING != 0 {
            // (a survivor remembered in the window loses GC_REM too; its
            // remembered-set entry stays: see `unage_lazy_on`)
            let rem = f & GC_REM != 0;
            let nf = f & !(GC_MARK | GC_AGING | GC_REM);
            match a.compare_exchange_weak(f, nf, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => {
                    promoted += rem as u64;
                    break;
                }
                Err(x) => f = x,
            }
        }
    }
    UNAGED_LAZY.fetch_add((i - h.aged_hdr) as u64, Ordering::Relaxed);
    UNAGED_PROMOTED.fetch_add(promoted, Ordering::Relaxed);
    h.aged_hdr = i;
}

/// Make the aged survivors of the last young collection young again: their
/// header lost `GC_MARK` in `young_finish`; the mark bitmap bit stayed so
/// that the lazy sweep saw them as live without reading headers. With every
/// block swept, clear the bit (an unmarked start = dead at the next sweep
/// unless marked again) and keep the block young so that sweep looks at it.
/// Runs on a mutator thread with the heap lock (the mark bitmap is written
/// only under that lock outside pauses), before any collection starts.
pub(crate) unsafe fn unage_pending(h: &mut Heap) {
    unage_bitmaps(h, usize::MAX);
}

/// Ordinary allocation slow paths finish a bounded suffix at a time. A
/// synchronous drain (including every path into another collection) must
/// still finish both passes. No bitmap changes until the sweep is done.
unsafe fn unage_bitmaps(h: &mut Heap, max: usize) {
    if h.aged_pending.is_empty() || !h.sweep.is_empty() || !h.sweep_large.is_empty() || current().is_null() {
        return;
    }
    if max != usize::MAX && h.aged_hdr < h.aged_pending.len() {
        return;
    }
    UNAGED_FORCED[0].fetch_add(h.aged_pending.len().saturating_sub(h.aged_hdr) as u64, Ordering::Relaxed);
    unage_headers(h, usize::MAX);
    let keep = h.aged_pending.len().saturating_sub(max);
    UNAGED.fetch_add((h.aged_pending.len() - keep) as u64, Ordering::Relaxed);
    for &p in &h.aged_pending[keep..] {
        // Objects made old in the meantime stay marked.
        if (*(p as *mut Header)).flags & (GC_MARK | GC_LARGE) != 0 {
            continue;
        }
        let b = block_of(p);
        let g = granule(p);
        debug_assert!(bm_get(b, OFF_START_BM, g));
        bm_clear(b, OFF_MARK_BM, g);
        if *young(b) == 0 {
            *young(b) = 1;
            h.young_blocks.push(b);
        }
    }
    h.aged_hdr = keep;
    if keep == 0 {
        h.aged_pending = Vec::new();
    } else {
        h.aged_pending.truncate(keep);
    }
}

unsafe fn sweep_done(h: &mut Heap) {
    // (with `unage_lazy_on` the header pass may still be in progress: the
    // allocation slow path finishes it in chunks, then runs this)
    unage_bitmaps(h, 1024);
    if h.sweep_full {
        sweep_done_full(h);
    }
    if h.trim_pending {
        h.trim_pending = false;
        let t = Instant::now();
        trim_free(h);
        crate::profile::sweep(h, PH_LAZY_SWEEP, t.elapsed().as_nanos() as u64);
    }
    crate::profile::update_space(h);
}

// (Lazy unaging, rt17: deferring the unmarking of long aging lists to later
// pauses, was removed by rt18: it corrupted the heap under Rails, rails_ar
// smoke SEGV 2 of 3, and its cause was not found.)

pub unsafe fn finish_sweep(h: &mut Heap) {
    if !h.sweep.is_empty() || !h.sweep_large.is_empty() {
        sweep_some(h, &mut Budget::unlimited());
    }
    // (the sweep list was empty, or a helper thread finished it)
    unage_pending(h);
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
        let m = std::env::var("JDRUBY_GC_SMALL_HEADROOM_MB").ok().and_then(|s| s.parse::<usize>().ok()?.checked_mul(1 << 20)).unwrap_or(SMALL_HEADROOM);
        (g, m)
    })
}

unsafe fn sweep_done_full(h: &mut Heap) {
    h.stats.old_objects = h.full_allocated.saturating_sub(h.stats.freed_objects);
    h.sweep_full = false;
    let live = h.sweep_live_lines * LINE_SIZE + if live_large_exact() { h.cycle_live_large.min(h.large_bytes) } else { h.large_bytes };
    let ext = EXTERNAL.load(Ordering::Relaxed);
    let total = live.saturating_add(ext.max(0) as usize);
    h.stats.live_bytes = live as u64;
    // old-space garbage this cycle found: bytes freed by the full sweep
    // (`old_at_cycle - live` was 0 on the first cycle: objects allocated
    // during the cycle are black and count as live)
    let garbage = std::mem::take(&mut h.full_freed);
    h.promoted_garbage.push(garbage);
    // Avoid repeated, low-yield scans while building a large live graph.
    // Recompute after every major. Keep the tighter free-page retention
    // policy and respect both hard and soft memory limits.
    h.high_survival = h.tenure_all
        && live >= 16 << 20
        && live > h.old_at_cycle.saturating_add(h.old_at_cycle / 4)
        && garbage <= live / 50;
    // promotion gate (`adapt_tenure`): old garbage over a quarter of the
    // live size blocks tenuring everything; under a tenth releases it
    if garbage > live / 4 {
        h.tenure_block = tenure_gate();
    } else if garbage < live / 10 {
        h.tenure_block = false;
    }
    let now = Instant::now();
    if let Some(t) = h.pacer_last {
        let span = now.duration_since(t).as_nanos().max(1) as u64;
        let pct = h.full_gc_ns.saturating_mul(100) / span;
        let target = h.cfg.gc_cpu_pct as u64;
        if pct > target {
            h.growth_pct = h.growth_pct.saturating_add(h.growth_pct / 4);
        } else if pct.saturating_mul(2) < target {
            h.growth_pct -= h.growth_pct.div_ceil(5);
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
    let mut goal = (total / 100).saturating_mul(h.growth_pct);
    if total < SMALL_LIVE && h.cfg.min_growth_pct != h.cfg.max_growth_pct {
        let (pct, headroom) = small_policy();
        goal = goal.max((total / 100).saturating_mul(pct)).max(total.saturating_add(headroom));
    }
    h.full_threshold = h.cfg.initial_heap.max(goal);
    let headroom = h.full_threshold.saturating_sub(total);
    h.full_trigger = h.full_threshold - h.cycle_alloc.min(headroom / 2);
    h.need_full = false;
    if memlog_on() {
        memlog(h, "full_end", &format!("garbage_mb={:.1} old_at_cycle_mb={:.1} goal_mb={:.1} growth={}", garbage as f64 / 1048576.0, h.old_at_cycle as f64 / 1048576.0, h.full_threshold as f64 / 1048576.0, h.growth_pct));
    }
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
    // The heap does not grow back past the old-space trigger (old factor x
    // last live size, `young_finish`), which is below the pacer's goal for
    // small heaps (live x 400%): retaining up to that goal kept ~4x the live
    // size resident (Rails server: 94 MB GC heap for 23 MB live).
    let mut thr = h.full_threshold;
    let f = old_factor(false);
    if f != 0 && h.stats.full_collections > 0 {
        let live = (h.stats.live_bytes as usize).max(h.cfg.initial_heap / 4);
        thr = thr.min((live / 100).saturating_mul(f));
    }
    let goal = thr.saturating_sub(h.large_bytes) / BLOCK_SIZE * 11 / 10;
    let by_goal = h.young_limit / BLOCK_SIZE + 2 + goal.saturating_sub(used);
    if h.over_limit {
        // near `JDRUBY_GC_MEMLIMIT`: keep 1 MiB of free blocks only
        return ((1 << 20) / BLOCK_SIZE).min(by_goal);
    }
    if !retain_demand_on() {
        return by_goal;
    }
    // gcx3: retain what the allocator actually took from the free list
    // between trims (decayed maximum, +25%, at least 1 MB), not a whole
    // young space + the headroom to the goal: young allocation goes to the
    // holes of recyclable blocks first (`acquire_block`), so on a
    // fragmented heap (Rails: live data in 1700 partial blocks at 39%
    // occupancy) the free list is barely used and 20-28 MB of wholly free
    // blocks stayed resident. `JDRUBY_GC_RETAIN_DEMAND=0`: old policy.
    (h.free_demand + h.free_demand / 4 + (1 << 20) / BLOCK_SIZE).min(by_goal)
}
fn retain_demand_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_RETAIN_DEMAND").map_or(true, |s| s != "0"))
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
    // free-list demand since the last trim: decayed maximum (7/8 per trim)
    h.free_demand = core::mem::take(&mut h.free_taken).max(h.free_demand - h.free_demand / 8);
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
    collections: u64,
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
/// crash1 diagnostics: `JDRUBY_GC_WATCH=<hex address>` prints every GC
/// event on that one large object (card barrier, adoption, retirement,
/// card scan, remembered-set decisions) to stderr. 0 = off.
pub(crate) static WATCH: AtomicUsize = AtomicUsize::new(0);
pub(crate) fn watch_init() {
    if let Some(a) = std::env::var("JDRUBY_GC_WATCH").ok().and_then(|s| usize::from_str_radix(s.trim_start_matches("0x"), 16).ok()) {
        WATCH.store(a, Ordering::Relaxed);
    }
}
#[inline(always)]
pub(crate) fn watched(o: usize) -> bool {
    let w = WATCH.load(Ordering::Relaxed);
    w != 0 && w == o
}
/// Diagnostics: the embedder's description of a live object (`set_describe_obj_hook`).
pub static DESCRIBE_OBJ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
unsafe fn describe_obj(w: u64) -> String {
    let f = DESCRIBE_OBJ.load(Ordering::Relaxed);
    if f == 0 {
        return format!("class {}", describe_class((*(w as *const Header)).class.0));
    }
    core::mem::transmute::<usize, fn(u64) -> String>(f)(w)
}
/// Per-pause root provider breakdown (index = registration order), filled
/// when pause logging is on and printed by `pause_end` for logged pauses.
pub const NPROV: usize = 16;
#[allow(clippy::declare_interior_mutable_const)]
const AZ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static PROV_NS: [std::sync::atomic::AtomicU64; NPROV] = [AZ; NPROV];
pub static PROV_PUSHED: [std::sync::atomic::AtomicU64; NPROV] = [AZ; NPROV];
#[allow(clippy::declare_interior_mutable_const)]
const SN: Mutex<String> = Mutex::new(String::new());
pub static PROV_NAMES: [Mutex<String>; NPROV] = [SN; NPROV];
/// crash1 watch log (`JDRUBY_GC_WATCH`): events are kept in memory (writing
/// them out changed the timing enough to hide the bug) and printed when the
/// verifier fails.
static WLOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub(crate) fn wlog(s: String) {
    let mut g = lock(&WLOG);
    if g.len() >= 20_000 {
        g.drain(..10_000);
    }
    g.push(s);
}
/// `STACK_WORDS` at the start of the current pause.
static PAUSE_SW0: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Remembered-set entries processed by the current pause (trace output).
static PAUSE_REMSET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe fn pause_begin(h: &mut Heap, kind: u8) -> Pause {
    let t0 = Instant::now();
    let collections = h.stats.full_collections + h.stats.young_collections;
    if kind != P_WALK {
        h.profile.begin(t0, h.stats.moved_objects, kind != P_YOUNG);
    }
    let me = current();
    let mut regs = [0u64; NREGS];
    let sp = capture(&mut regs);
    if !me.is_null() {
        (*me).sp = sp;
        (*me).regs = regs;
        snapshot_own_stack(me, sp);
    }
    crate::thread::wd_pause_begin(kind);
    let tg = stop_world(me);
    h.in_pause = true;
    // survivors of the last young collection still carrying their marks
    // (`unage_lazy_on`): no pause may see them
    UNAGED_FORCED[1].fetch_add(h.aged_pending.len().saturating_sub(h.aged_hdr) as u64, Ordering::Relaxed);
    unage_headers(h, usize::MAX);
    for &r in tg.list.iter() {
        crate::heap::close_tlab(&mut (*r).tlab);
    }
    h.stats.phase_ns[PH_STOP] += t0.elapsed().as_nanos() as u64;
    h.stats.total_stop_ns += t0.elapsed().as_nanos() as u64;
    PAUSE_REMSET.store(0, Ordering::Relaxed);
    let trace = TRACE_NS.load(Ordering::Relaxed) != 0 || PAUSE_LIMIT_NS.load(Ordering::Relaxed) != 0;
    if trace {
        for i in 0..NPROV {
            PROV_NS[i].store(0, Ordering::Relaxed);
            PROV_PUSHED[i].store(0, Ordering::Relaxed);
        }
        PAUSE_SW0.store(STACK_WORDS.load(Ordering::Relaxed), Ordering::Relaxed);
        for d in STACK_DIAG.iter() {
            d.store(0, Ordering::Relaxed);
        }
    }
    let ru0 = if trace { rusage_thread() } else { (0, 0) };
    Pause { t0, tg, kind, collections, ph0: h.stats.phase_ns, ru0, cpu0: thread_cpu_ns(), stop_ns: t0.elapsed().as_nanos() as u64 }
}

unsafe fn pause_end(h: &mut Heap, p: Pause) {
    lock(&SELF_SNAP).0 = 0;
    h.in_pause = false;
    resume_world(p.tg);
    crate::thread::wd_pause_end();
    let pause = p.t0.elapsed().as_nanos() as u64;
    let s = &mut h.stats;
    s.last_pause_ns = pause;
    s.pause_count += 1;
    s.max_pause_ns = s.max_pause_ns.max(pause);
    s.total_pause_ns += pause;
    crate::heap::STAT_PAUSE_NS.store(s.total_pause_ns, Ordering::Relaxed);
    if p.kind == P_WALK {
        // a heap walk for ObjectSpace: not GC work
    } else if p.kind != P_YOUNG {
        h.full_gc_ns += pause;
    } else {
        h.young_gc_acc_ns += pause;
    }
    let cpu = thread_cpu_ns().saturating_sub(p.cpu0);
    h.pauses.push((p.kind, pause, cpu));
    if p.kind != P_WALK {
        let done = h.stats.full_collections + h.stats.young_collections != p.collections;
        let sweep = h.stats.phase_ns[PH_SWEEP] - p.ph0[PH_SWEEP];
        crate::profile::pause(h, pause, sweep, done);
    }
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
        d.push_str(&format!(
            " stack_words={} words_ms={:.3} frames={} frames_ms={:.3} pinned={} heap_words={} ranges={}/{} range_words={}",
            STACK_WORDS.load(Ordering::Relaxed) - PAUSE_SW0.load(Ordering::Relaxed),
            STACK_DIAG[0].load(Ordering::Relaxed) as f64 / 1e6,
            STACK_DIAG[2].load(Ordering::Relaxed),
            STACK_DIAG[1].load(Ordering::Relaxed) as f64 / 1e6,
            STACK_DIAG[3].load(Ordering::Relaxed),
            STACK_DIAG[4].load(Ordering::Relaxed),
            STACK_DIAG[6].load(Ordering::Relaxed),
            STACK_DIAG[5].load(Ordering::Relaxed),
            STACK_DIAG[7].load(Ordering::Relaxed)
        ));
        for i in 0..NPROV {
            let ns = PROV_NS[i].load(Ordering::Relaxed);
            if ns >= 20_000 {
                let n = lock(&PROV_NAMES[i]).clone();
                d.push_str(&format!(" root[{i}:{}]={:.3}/{}", n.rsplit("::").take(2).collect::<Vec<_>>().join("<"), ns as f64 / 1e6, PROV_PUSHED[i].load(Ordering::Relaxed)));
            }
        }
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
    crate::thread::WD_PHASE.store(ph as u8, Ordering::Relaxed);
    let r = f(h);
    h.stats.phase_ns[ph] += t.elapsed().as_nanos() as u64;
    r
}

/// Collect every thread's remembered objects (and retire TLABs if asked).
unsafe fn take_remsets(h: &mut Heap, tg: &Threads, retire_tlabs: bool) -> Vec<usize> {
    let mut remset: Vec<usize> = core::mem::take(&mut *lock(&GLOBAL_REMSET));
    for &r in tg.list.iter() {
        if retire_tlabs {
            retire(h, tg, &mut (*r).tlab);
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
    let tr = TRACE_NS.load(Ordering::Relaxed) != 0;
    let pl = tr || PAUSE_LIMIT_NS.load(Ordering::Relaxed) != 0;
    for (i, f) in roots.into_iter().enumerate() {
        let t = pl.then(Instant::now);
        let s0 = v.stack.len();
        f(v);
        if let Some(t) = t {
            let ns = t.elapsed().as_nanos() as u64;
            if i < NPROV {
                PROV_NS[i].fetch_add(ns, Ordering::Relaxed);
                PROV_PUSHED[i].fetch_add(v.stack.len().saturating_sub(s0) as u64, Ordering::Relaxed);
            }
            if !tr {
                continue;
            }
            if ns > 200_000 {
                eprintln!("JDGC trace   slow root provider #{i} {:#x} {:.3}ms pushed={}", f as usize, ns as f64 / 1e6, v.stack.len().saturating_sub(s0));
            }
        }
    }
}

/// Suspended stack words settled by comparing the current word with the
/// preceding scan. Even an unresumed stack can be written via a closure.
pub(crate) static RANGE_CACHED_WORDS: AtomicU64 = AtomicU64::new(0);
/// An exiting thread's cached stack hits (`unregister_thread`): a new
/// thread may get the same record address and stack.
pub(crate) fn range_cache_forget_thread(rec: usize) {
    stack_prev_forget(rec | 1);
    stack_prev_forget(rec | 2);
}
fn range_cache_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::young_roots_switch("JDRUBY_GC_RANGE_CACHE"))
}

/// Conservative scan of the words `[lo, hi)` with the heap span check done
/// here, in the loop (a word outside every granule ever used costs a load
/// and two compares).
#[inline(never)]
unsafe fn scan_words(v: &mut Visitor, lo: usize, hi: usize) {
    let (plo, phi) = ((*v.idx).pages.lo, (*v.idx).pages.hi);
    let mut a = lo;
    while a < hi {
        let w = core::ptr::read_volatile(a as *const u64);
        a += 8;
        let k = (w as usize) >> crate::heap::PAGE_SHIFT;
        if k < plo || k > phi {
            continue;
        }
        v.visit_conservative(w);
    }
}

/// A registration number is a hint for cache locality, never a guarantee
/// of immutability. Re-read all words, including in repeated termination
/// attempts, regardless of pre-scanning or incremental marking settings.
unsafe fn scan_range(v: &mut Visitor, key: usize, lo: usize, hi: usize, seq: u64) {
    let n = hi.saturating_sub(lo) / 8;
    if key & 1 == 0 {
        // (thread stacks are counted by `scan_thread`)
        STACK_WORDS.fetch_add(n as u64, Ordering::Relaxed);
    }
    STACK_DIAG[5].fetch_add(1, Ordering::Relaxed);
    STACK_DIAG[6].fetch_add(1, Ordering::Relaxed);
    STACK_DIAG[7].fetch_add(n as u64, Ordering::Relaxed);
    if v.is_young() && v.epoch != 0 && !v.evac && (range_cache_on() || young_scan_skip_on()) {
        scan_words_delta(v, key, lo, hi, Some(seq));
    } else {
        scan_words(v, lo, hi);
    }
}

/// gcx3: the previous conservative scan of a stack range (a running thread's
/// stack or a suspended coroutine's) in a young collection
/// (`scan_words_delta`).
struct PrevScan {
    /// young collection (`Visitor::epoch`) of that scan, the full-cycle
    /// count (`FULL_STARTS`), the page-set generation (`PAGES_GEN`) and the
    /// registration number of the suspended stack, if any.
    seq: Option<u64>,
    epoch: u64,
    fulls: u64,
    pgen: u64,
    hi: usize,
    n: usize,
    batches: Vec<StackBatch>,
}

// Keep words contiguous. An unchanged group in a parked stack can skip
// reading most of the tags, but it must still recheck every slot where a
// new object could have appeared, even in the same collection.
const STACK_BATCH: usize = u32::BITS as usize;
#[derive(Default)]
struct StackBatch {
    words: [u64; STACK_BATCH],
    // 0 outside the span, 1 object pointer with tag, 2 possible allocation,
    // 3 old block, 4 no heap page. Indices count down from the stack base.
    tags: [usize; STACK_BATCH],
    retry: u32,   // classes 2 and 3
    objects: u32, // class 1
}

impl StackBatch {
    /// Compare every word, including slots writable from another context.
    /// The caller has checked that this whole batch is inside both ranges.
    #[inline]
    unsafe fn unchanged(&self, top: usize) -> bool {
        let mut diff = 0;
        for j in 0..STACK_BATCH {
            let w = core::ptr::read_volatile((top - (j + 1) * 8) as *const u64);
            diff |= self.words[j] ^ w;
        }
        diff == 0
    }
}

static STACK_PREV: std::sync::LazyLock<Mutex<std::collections::HashMap<usize, PrevScan>>> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
/// Full cycles started / ended: a `PrevScan`'s object pointers from before
/// are not reused (a full cycle frees objects a young scan had found).
pub(crate) static FULL_STARTS: AtomicU64 = AtomicU64::new(0);
/// Stack words settled without a heap lookup / looked up by `scan_words_delta`.
pub(crate) static DELTA_SKIPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static DELTA_VISITED: AtomicU64 = AtomicU64::new(0);
/// `JDRUBY_GC_STACK_DELTA=1` turns `scan_words_delta` on. OFF by default:
/// measured (gcx3, bench/gc/README.md round 13) it does not pay: a plain
/// stack word costs ~4 ns (deep-recursion micro) to ~15 ns (Rails), the
/// compare-with-previous-scan ~5 ns, so the micro got 27% slower and the
/// Rails stack phase only 5-10% faster (most Rails stack words change
/// between scans or are cheap rejects). Kept for experiments.
fn stack_delta_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_STACK_DELTA").map_or(false, |s| s == "1"))
}
/// `JDRUBY_GC_RANGE_DELTA=0|1`: `scan_words_delta` for suspended coroutine
/// stacks that ran since their last scan (`scan_range`).
const RANGE_DELTA_DEFAULT: bool = false;
fn range_delta_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_RANGE_DELTA").map_or(RANGE_DELTA_DEFAULT, |s| s == "1"))
}
pub(crate) fn stack_prev_forget(key: usize) {
    lock(&STACK_PREV).remove(&key);
}

/// Conservative scan of the stack words `[lo, hi)` in a young collection,
/// reusing the previous scan of the same range (`key`). An incremental
/// young collection scans the running stack in its first pause and again in
/// every termination attempt (Rails: 2-4 attempts, 26k words), and the
/// suspended coroutine stacks that ran since the previous collection (10
/// ranges, 24k words) in its last pause, although they are parked in the
/// same frames with the same words; a Rails stack word costs ~15 ns to look
/// up (many point into the heap's address span), comparing it with the
/// previous scan ~1 ns. A word that still has the value it had at the
/// previous scan is settled by what that scan found:
/// * outside the heap span, or in a granule without heap memory (other
///   mappings: coroutine stacks, the Rust heap), with the page set
///   unchanged since: not a reference;
/// * hit an object, previous scan in THIS collection: the object was marked
///   and pinned by it and stays so until the collection ends (nothing is
///   unmarked, freed or moved inside a young collection);
/// * hit an object, previous scan in the PREVIOUS young collection with no
///   full cycle started or ended since: the object survived that collection
///   (that scan marked it) and nothing was freed since except what that
///   collection left unmarked, so the pointer is still that object: it is
///   pinned and marked again without the heap lookup;
/// * in a heap granule but not an object: looked up again (an object may
///   have been allocated at that address since: a stale word that became a
///   real reference by a store of the same value).
/// Changed and new words are looked up as usual. Frame-allocated objects
/// (`FL_STACK`) live in these words and are covered word by word; the
/// precise frame walk of `scan_thread` is not affected. Not used by the
/// verifier (`Visitor::verify`) nor by full cycles, which look up every
/// word. `seq` is None for the active stack.
unsafe fn scan_words_delta(v: &mut Visitor, key: usize, lo: usize, hi: usize, seq: Option<u64>) {
    let (plo, phi) = ((*v.idx).pages.lo, (*v.idx).pages.hi);
    let fulls = FULL_STARTS.load(Ordering::Relaxed);
    let pgen = crate::heap::PAGES_GEN.load(Ordering::Relaxed);
    let n = hi.saturating_sub(lo) / 8;
    let mut c = lock(&STACK_PREV);
    let p = c.entry(key).or_insert_with(|| PrevScan { seq, epoch: 0, fulls: 0, pgen: 0, hi: 0, n: 0, batches: Vec::new() });
    let same = p.fulls == fulls && p.epoch == v.epoch;
    let objs_ok = p.fulls == fulls && p.epoch + 1 == v.epoch;
    let reuse_parked = if same { young_scan_skip_on() } else { range_cache_on() };
    let reuse = seq.is_none() || (reuse_parked && (p.seq == seq || range_delta_on()));
    let valid = if reuse && p.hi == hi { p.n.min(n) } else { 0 };
    let pages_unchanged = p.pgen == pgen;
    let (mut skipped, mut visited) = (0u64, 0u64);
    p.batches.resize_with(n.div_ceil(STACK_BATCH), StackBatch::default);
    for (index, batch) in p.batches.iter_mut().enumerate().rev() {
        let base = index * STACK_BATCH;
        let len = (n - base).min(STACK_BATCH);
        let top = hi - base * 8;
        let unchanged = pages_unchanged && base + STACK_BATCH <= valid && batch.unchanged(top);
        let mut todo = if unchanged {
            let mask = batch.retry | if same { 0 } else { batch.objects };
            skipped += (STACK_BATCH - mask.count_ones() as usize) as u64;
            mask
        } else {
            u32::MAX >> (STACK_BATCH - len)
        };
        while todo != 0 {
            let j = todo.trailing_zeros() as usize;
            let bit = 1 << j;
            todo &= todo - 1;
            let w = if unchanged { batch.words[j] } else { core::ptr::read_volatile((top - (j + 1) * 8) as *const u64) };
            let k = (w as usize) >> crate::heap::PAGE_SHIFT;
            if base + j < valid && batch.words[j] == w {
                let tag = batch.tags[j];
                let still = match tag & 7 {
                    0 | 4 if pages_unchanged => true,
                    0 => k < plo || k > phi,
                    1 if same => true,
                    1 if objs_ok => {
                        // The previous young collection pinned and marked
                        // this object. Repeat both actions in this epoch.
                        let o = (tag & !7) as *mut Header;
                        if (*o).flags & (GC_LARGE | GC_PINNED) == GC_LARGE {
                            (*o).flags |= GC_PINNED;
                            v.pinned.push(o);
                        }
                        v.mark(o);
                        true
                    }
                    // Chunks stay mapped. A mutator can acquire an old
                    // block between slices, so always re-read its flag.
                    3 if p.fulls == fulls => *young(block_of(w as usize)) == 0,
                    4 => !(*v.idx).pages.contains(k),
                    _ => false,
                };
                if still {
                    skipped += 1;
                    continue;
                }
            }
            let tag = if k < plo || k > phi {
                0
            } else if !(*v.idx).pages.contains(k) {
                4
            } else {
                visited += 1;
                let old_skips = v.old_skips;
                let o = v.visit_conservative_ptr(w);
                if o.is_null() {
                    if old_skips == v.old_skips { 2 } else { 3 }
                } else {
                    o as usize | 1
                }
            };
            batch.words[j] = w;
            batch.tags[j] = tag;
            batch.retry = (batch.retry & !bit) | (u32::from(tag & 2 != 0) << j);
            batch.objects = (batch.objects & !bit) | (u32::from(tag & 7 == 1) << j);
        }
    }
    // No cached word below the current stack pointer can be reused.
    p.n = n;
    p.epoch = v.epoch;
    p.fulls = fulls;
    p.pgen = pgen;
    p.seq = seq;
    p.hi = hi;
    DELTA_SKIPPED.fetch_add(skipped, Ordering::Relaxed);
    DELTA_VISITED.fetch_add(visited, Ordering::Relaxed);
    if seq.is_some() {
        RANGE_CACHED_WORDS.fetch_add(skipped, Ordering::Relaxed);
        if n != 0 && skipped == n as u64 {
            STACK_SKIPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// `JDRUBY_GC_YOUNG_SCAN_SKIP=0` disables same-collection word reuse.
fn young_scan_skip_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::young_roots_switch("JDRUBY_GC_YOUNG_SCAN_SKIP"))
}
/// Parked stacks fully settled by comparing words (stats).
pub(crate) static STACK_SKIPPED: AtomicU64 = AtomicU64::new(0);

unsafe fn mark_from_roots(h: &mut Heap, v: &mut Visitor, tg: &Threads, b: &mut Budget, marked: &mut u64) -> bool {
    v.stack_objs.clear();
    timed(h, PH_ROOTS, |_| scan_providers(v));
    // BLOCKING protects the machine context, but does not prevent
    // another thread from updating an environment or pending exception.
    timed(h, PH_STACKS, |_| {
        for &r in tg.list.iter() {
            scan_thread(r, v);
        }
    });
    let ranges: Vec<(usize, usize, usize, usize, u64)> = lock(&STACK_RANGES).iter().map(|(&k, &(o, lo, hi, s))| (k, o, lo, hi, s)).collect();
    let prescan = v.is_young() && range_prescan_on();
    let mut done = vec![false; ranges.len()];
    loop {
        if !timed(h, PH_MARK, |_| v.drain(b, marked)) {
            return false;
        }
        let mut progress = false;
        let t = Instant::now();
        for (i, &(key, owner, lo, hi, seq)) in ranges.iter().enumerate() {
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
            scan_range(v, key, lo, hi, seq);
            if prescan && key & 1 == 0 {
                v.scanned.insert(key, seq);
            }
        }
        h.stats.phase_ns[PH_STACKS] += t.elapsed().as_nanos() as u64;
        if !progress {
            // previous scans of ranges this collection did not scan (owner
            // unreachable) and of ranges / threads that are gone
            let mut sp = lock(&STACK_PREV);
            for (i, r) in ranges.iter().enumerate() {
                if !done[i] {
                    sp.remove(&r.0);
                }
            }
            if sp.len() > ranges.len() + 2 * tg.list.len() {
                let live: HashSet<usize> = ranges.iter().map(|r| r.0).chain(tg.list.iter().flat_map(|&r| [r as usize | 1, r as usize | 2])).collect();
                sp.retain(|k, _| live.contains(k));
            }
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
            // crash1: which objects (class names, String bytes, Hash size)
            eprintln!("      = {} <- {}", describe_obj(p as u64), if from != 0 { describe_obj(from as u64) } else { "root".into() });
            let w = WATCH.load(Ordering::Relaxed);
            if let Some(&sz) = (w != 0).then(|| (*idx).large.get(&w)).flatten() {
                let cards = crate::heap::cards_of(w);
                let mut a = w + 24;
                while a + 8 <= w + sz {
                    if *(a as *const usize) == p {
                        eprintln!("      in watched buffer at +{:#x} card {} = {}", a - w, (a - w) >> crate::heap::CARD_SHIFT, *cards.add((a - w) >> crate::heap::CARD_SHIFT));
                    }
                    a += 8;
                }
            }
        }
        if WATCH.load(Ordering::Relaxed) != 0 {
            let g = lock(&WLOG);
            eprintln!("JDGC watch log ({} events, last 400):", g.len());
            for l in g.iter().rev().take(400).collect::<Vec<_>>().into_iter().rev() {
                eprintln!("{l}");
            }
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
    report_escapes(&v, what);
    h.stats.verified += 1;
}

/// Heap objects referring to frame-allocated (`FL_STACK`) objects: a missed
/// materialisation at an escape point. Aborts with both objects described.
unsafe fn report_escapes(v: &Visitor, what: &str) {
    if v.escapes.is_empty() {
        return;
    }
    eprintln!("JDGC verify ({what}): {} heap objects refer to stack-allocated objects (escape bug: missed materialisation)", v.escapes.len());
    for &(s, from) in v.escapes.iter().take(20) {
        eprintln!(
            "  stack {s:#x} kind={} flags={:#x} referenced from heap {from:#x} kind={} flags={:#x}",
            (*(s as *const Header)).kind_bits(),
            (*(s as *const Header)).flags,
            (*(from as *const Header)).kind_bits(),
            (*(from as *const Header)).flags
        );
        eprintln!("      = {} <- {}", describe_obj(s as u64), describe_obj(from as u64));
    }
    eprintln!("{}", std::backtrace::Backtrace::force_capture());
    std::process::abort();
}

/// Weak slots and weak callbacks (marking complete, world stopped).
/// Diagnostics: ns in the weak slots ([0]) and in each weak callback, in
/// registration order ([1..]; the last entry collects the rest).
pub(crate) static WEAK_NS: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
unsafe fn process_weak(h: &mut Heap, young: bool) {
    use core::cell::Cell;
    timed(h, PH_WEAK, |h| {
        let t_w = Instant::now();
        let slots: Vec<usize> = lock(&WEAK_SLOTS).iter().copied().collect();
        let (mut checked, mut kept) = (0, 0);
        for s in slots {
            let slot = s as *mut Value;
            let val = *slot;
            if val.is_heap() {
                checked += 1;
                if is_fwd(val.as_ptr()) {
                    *slot = (*val.as_ptr()).class;
                } else if (*val.as_ptr()).flags & (GC_MARK | crate::FL_STACK) == 0 {
                    *slot = Value::NIL;
                }
                kept += u64::from(slot.read().is_heap());
            }
        }
        h.profile.weak(checked, kept, false);
        WEAK_NS[0].fetch_add(t_w.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let cbs: Vec<WeakFn> = lock(&WEAK_CBS).clone();
        for (i, cb) in cbs.into_iter().enumerate() {
            let t = Instant::now();
            let ctx = WeakCtx {
                young, saw_young: Cell::new(false), checked: Cell::new(0),
                kept: Cell::new(0), finalizers: Cell::new(false),
            };
            cb(&ctx);
            h.profile.weak(ctx.checked.get(), ctx.kept.get(), ctx.finalizers.get());
            WEAK_NS[(i + 1).min(WEAK_NS.len() - 1)].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    });
}

/// Estimated end-of-collection cost of `n` aging objects (one header write
/// each, mostly cache misses: ~8 ns measured, 32k objects 0.25 ms).
fn finish_cost_ns(n: usize) -> u64 {
    // gcx5: with `unage_lazy_on` the terminating pause no longer does that
    // work, but the estimate stays: taken off every slice's budget it also
    // paces marking. Without it (measured on the lane, Rails) slices ran
    // their full budget, 0.28 instead of 0.11 ms median, and the mark phase
    // took 705 instead of 265 ms per run for the same collections.
    n as u64 * 8
}

/// `JDRUBY_GC_CAP_PROMOTE=0`: keep aging objects young when the aging cap
/// is reached (old behaviour, for A/B and the unit test).
fn cap_promote() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_CAP_PROMOTE").map_or(true, |s| s != "0"))
}

/// `JDRUBY_GC_TENURE_GATE=0`: tenure everything on high survival even when
/// full cycles keep finding promoted garbage (`Heap::tenure_block`).
fn tenure_gate() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_TENURE_GATE").map_or(true, |s| s != "0"))
}

/// `JDRUBY_GC_TERM_DEFER=0`: never postpone a young termination attempt to
/// the next pause (`YoungState::term_defers`; A/B and tests).
fn term_defer() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_TERM_DEFER").map_or(true, |s| s != "0"))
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
/// `base` at k = 4 to `RUNAWAY_CAP_NS` at k = `RUNAWAY_HARD` / 4 (never
/// below `base`). A ramp in multiples of `base` was too flat for short
/// slices: with 2 us slices a heavily mutated cycle never caught up
/// (tests::incremental_cycle_multi_thread "too few cycles ran").
pub(crate) fn runaway_ns(base: u64, k: usize) -> u64 {
    let cap = RUNAWAY_CAP_NS;
    if base >= cap {
        return base;
    }
    let span = (RUNAWAY_HARD / 4 - 4) as u64;
    let step = (k.saturating_sub(4) as u64).min(span);
    (base + (cap - base) * step / span).max(base + base * step / 4).min(cap)
}

fn young_budget_ns(h: &Heap) -> u64 {
    let ns = if h.cfg.young_pause_ns != 0 { h.cfg.young_pause_ns } else { h.cfg.slice_ns }.max(1);
    ns - ns.div_ceil(4)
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
    // stopping the world, roots and finishing take part of the pause
    Budget::new(young_budget_ns(h), usize::MAX)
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
                if check_large_on() {
                    lock(&DBG_REM).2.insert(e);
                }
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
    if check_large_on() {
        let mut g = lock(&DBG_REM);
        g.2.clear();
        g.3 = std::mem::take(&mut g.0);
        g.4 = std::mem::take(&mut g.1);
    }
    // normally empty: collections wait for the lazy sweep
    timed(h, PH_SWEEP, |h| finish_sweep(h));
    let remset = timed(h, PH_MISC, |h| {
        unpin(h);
        take_remsets(h, &pz.tg, true)
    });
    h.card_tag ^= 1;
    let w = WATCH.load(Ordering::Relaxed);
    if w != 0 {
        let inrs = remset.iter().filter(|&&e| e & !1 == w).map(|&e| e & 1).collect::<Vec<_>>();
        wlog(format!("JDGC watch young start #{} tag={} watched in remset={:?}", h.gc_count, h.card_tag, inrs));
    }
    let st = YoungState {
        stack: Vec::with_capacity(4096),
        ranges: Vec::new(),
        aging: Vec::new(),
        large_aging: Vec::new(),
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
        term_deferred: false,
        term_defers: 0,
        scanned: Default::default(),
    };
    let mut b = young_budget(h);
    young_mark(h, pz, Box::new(st), &mut b, true);
}

/// `JDRUBY_GC_CHECK_LARGE=1` (debug aid, cheap next to `JDRUBY_GC_VERIFY`):
/// at the end of every young collection, before its sweep, every word of
/// every old large object that is the exact start of an unmarked block
/// object (about to be freed, or a stale word) is reported with its card
/// byte and the buffer's remembered state. A reference that a missed card
/// or remembered-set entry loses shows up here at the collection that
/// frees it, not at the later use.
fn check_large_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JDRUBY_GC_CHECK_LARGE").is_some())
}

/// `JDRUBY_GC_CHECK_LARGE` bookkeeping: deferred entries kept / dropped (bit
/// already set) at the end of this and the previous young collection, and
/// remembered-set entries processed in this one.
type DbgSet = HashSet<usize>;
static DBG_REM: std::sync::LazyLock<Mutex<(DbgSet, DbgSet, DbgSet, DbgSet, DbgSet)>> = std::sync::LazyLock::new(|| Mutex::new(Default::default()));

#[cold]
unsafe fn check_large(h: &Heap, aging: &[*mut Header], rem: &[*mut Header]) {
    let dbg = lock(&DBG_REM);
    use crate::heap::{cards_of, CARD_SHIFT};
    static REPORTS: AtomicUsize = AtomicUsize::new(0);
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let rems: HashSet<usize> = rem.iter().map(|&e| e as usize).collect();
    let n_aging = aging.len();
    for (&o, &sz) in idx.large.iter() {
        let l = o as *mut Header;
        let lf = (*l).flags;
        if lf & GC_MARK == 0 || lf & GC_AGING != 0 {
            continue;
        }
        let cards = cards_of(o);
        let mut a = o + 16;
        while a + 8 <= o + sz {
            let w = *(a as *const u64) as usize;
            a += 8;
            if !Value(w as u64).is_heap() || w == o || idx.chunk_of(w).is_none() {
                continue;
            }
            let Some(q) = idx.find(w, false) else { continue };
            let qf = (*q).flags;
            if qf & GC_MARK != 0 || bm_get(block_of(w), OFF_MARK_BM, granule(w)) {
                continue;
            }
            let c = *cards.add((a - 8 - o) >> CARD_SHIFT);
            // a class word of 0 or a kind that is not plausible: stale word
            if REPORTS.fetch_add(1, Ordering::Relaxed) < 40 {
                eprintln!(
                    "JDGC check-large: old large {o:#x} (flags={lf:#x} size={sz} crem={} in_rem={} kept={} dropped={} seen={} prev_kept={} prev_dropped={} full#={}) word +{} -> unmarked {w:#x} (flags={qf:#x} kind={} class={:#x}) card={c} tag={} young#={} aging={n_aging}",
                    lf & GC_CREM != 0,
                    rems.contains(&(o | 1)),
                    dbg.0.contains(&(o | 1)),
                    dbg.1.contains(&(o | 1)),
                    dbg.2.contains(&(o | 1)),
                    dbg.3.contains(&(o | 1)),
                    dbg.4.contains(&(o | 1)),
                    h.stats.full_collections,
                    a - 8 - o,
                    (*q).kind_bits(),
                    (*q).class.0,
                    h.card_tag,
                    h.stats.young_collections + 1
                );
            }
        }
    }
}

/// Tests: trace `n` slots at `from` inside old large `l` as an incremental
/// young collection does when it traces `l` (`visit_slice` ->
/// `visit_slice_carded`), with `l` already carrying GC_CREM (an entry
/// pending in a remembered set). Returns whether `l` was recorded in the
/// deferred remembered list. Marks made are undone.
#[cfg(test)]
pub(crate) unsafe fn test_carded_trace_records(l: *mut Header, from: *mut Value, n: usize) -> bool {
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*idx, true, Vec::new());
    v.defer_rem = true;
    v.card_tag = 2;
    v.visit_slice(from, n);
    let rec = v.rem.contains(&((l as usize | 1) as *mut Header));
    for &p in v.aging.iter().chain(v.stack.iter()) {
        (*p).flags &= !(GC_MARK | GC_AGING | GC_AGED);
    }
    rec
}

/// Card tag of the running incremental young collection (between pauses).
pub(crate) fn young_card_tag(h: &Heap) -> Option<u8> {
    match &h.cycle {
        Cycle::Young(st) => Some(st.card_tag),
        _ => None,
    }
}

/// Was large object `o` first marked by the running young collection (it
/// was young when the collection started: its card bytes do not describe
/// its young references)? Between pauses only (`adopt_buffer`).
pub(crate) fn young_marked_now(h: &Heap, o: usize) -> bool {
    match &h.cycle {
        Cycle::Young(st) => st.new_large.contains(&o),
        _ => false,
    }
}

/// Large object `o` (an adopted buffer) gets `GC_CREM` and a remembered-set
/// entry at the end of the running young collection (`Visitor::defer_rem`).
pub(crate) fn young_defer_card_rem(h: &mut Heap, o: usize) {
    if watched(o) {
        wlog(format!("JDGC watch young_defer_card_rem in_young={}", matches!(h.cycle, Cycle::Young(_))));
    }
    if let Cycle::Young(st) = &mut h.cycle {
        st.rem.push((o | 1) as *mut Header);
    }
}

/// gcx5 `JDRUBY_GC_RANGE_PRESCAN` (default on, needs the young scan skip
/// and incremental young collections; 0 = off): the stacks of suspended
/// contexts (`STACK_RANGES`: parked threads and coroutines) used to be
/// scanned all at once in the terminating pause of a young collection
/// (Rails: 10 ranges, 24k words, 0.37 ms of a 1.4 ms pause), because the
/// earlier pauses run out of budget before reaching them. Each marking
/// slice scans one that this collection has not scanned in its current
/// registration (`Visitor::scanned`), recording every word and what it hit
/// (`scan_words_delta`, `STACK_PREV`); the terminating pause compares the
/// range with that record and looks up only words that changed or that hit
/// no object then. (The first version skipped such a range outright, as
/// `young_scan_skip` did for ranges scanned by an earlier termination
/// attempt: a parked range does change, see `mark_from_roots`.) Scanning
/// early is the conservative direction: what the range held when scanned
/// stays marked to the end of the collection.
fn range_prescan_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| young_incremental() && young_scan_skip_on() && std::env::var("JDRUBY_GC_RANGE_PRESCAN").map_or(true, |v| v != "0"))
}
pub(crate) static RANGE_PRESCANS: AtomicU64 = AtomicU64::new(0);

/// Scan one parked range for `range_prescan_on` (world stopped).
unsafe fn prescan_range(v: &mut Visitor) {
    let pick = {
        let g = lock(&STACK_RANGES);
        g.iter()
            .find(|&(&k, &(o, _, _, s))| k & 1 == 0 && v.scanned.get(&k) != Some(&s) && (o == 0 || is_marked(o as *mut Header)))
            .map(|(&k, &(_, lo, hi, s))| (k, lo, hi, s))
    };
    if let Some((key, lo, hi, seq)) = pick {
        scan_range(v, key, lo, hi, seq);
        v.scanned.insert(key, seq);
        RANGE_PRESCANS.fetch_add(1, Ordering::Relaxed);
    }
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
    v.keep_young = !h.allow_full_mark;
    v.card_tag = st.card_tag;
    // big slices inside large objects are scanned in budgeted chunks
    v.split = young_incremental();
    v.defer_rem = young_incremental();
    v.ranges = core::mem::take(&mut st.ranges);
    v.aging = core::mem::take(&mut st.aging);
    v.large_aging = core::mem::take(&mut st.large_aging);
    v.rem = core::mem::take(&mut st.rem);
    v.new_large = core::mem::take(&mut st.new_large);
    v.scanned = core::mem::take(&mut st.scanned);
    let mut marked = st.marked;
    // the terminating pause also unmarks (or promotes) every aging object:
    // leave room for it in this pause's budget
    if young_incremental() {
        b.shrink(finish_cost_ns(v.aging.len()), 40_000);
    }
    let mut pend = core::mem::take(&mut st.pend);
    if !first {
        // barrier buffers: black objects that received unmarked references
        pend.extend(take_remsets(h, &pz.tg, false));
    }
    let mut cur = st.card_cur.take();
    v.epoch = st.epoch;
    v.root_quota = if young_incremental() { root_quota_for(h, b) } else { usize::MAX };
    if !first && range_prescan_on() {
        timed(h, PH_STACKS, |_| prescan_range(&mut v));
    }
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
    } else if done && !st.roots_pending && !st.term_deferred && st.term_defers < 6 && term_defer()
        && b.remaining_ns() < young_finish_reserve(h, v.aging.len()).max(young_budget_ns(h) / 2)
    {
        // Reserve one fresh slice for termination. The lazy header pass is
        // paid by future allocations. Reserving it again here used to defer
        // six times even when there was no marking left to do.
        st.term_defers += 1;
        st.term_deferred = true;
        done = false;
    } else if done && !st.roots_pending {
        st.term_deferred = false;
        // termination attempt: everything allocated so far becomes part of
        // this collection; all roots are rescanned in this pause
        let force = st.attempts >= 8;
        if TRACE_NS.load(Ordering::Relaxed) != 0 {
            eprintln!("JDGC trace   young term attempt={} force={force} left_us={} pend={} stack={}", st.attempts, b.remaining_ns().min(1 << 40) / 1000, pend.len(), v.stack.len());
        }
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
    if done && first && st.term_defers == 0 && term_defer() && b.remaining_ns() < young_finish_reserve(h, v.aging.len()) {
        st.term_defers += 1;
        // a one-pause collection whose aging work no longer fits: finish
        // in the next pause (a termination attempt, as for any slice)
        st.term_deferred = true;
        done = false;
    }
    h.pinned.append(&mut v.pinned);
    if !done {
        st.stack = core::mem::take(&mut v.stack);
        st.ranges = core::mem::take(&mut v.ranges);
        st.aging = core::mem::take(&mut v.aging);
        st.large_aging = core::mem::take(&mut v.large_aging);
        st.rem = core::mem::take(&mut v.rem);
        st.new_large = core::mem::take(&mut v.new_large);
        st.scanned = core::mem::take(&mut v.scanned);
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
        h.next_slice = h.young_alloc.saturating_add(h.cfg.slice_bytes >> (during / quarter).min(6));
        pause_end(h, pz);
        return;
    }
    debug_assert!(pend.is_empty());
    let tm = Instant::now();
    let mut aging = core::mem::take(&mut v.aging);
    let mut rem = core::mem::take(&mut v.rem);
    let mut large_aging = core::mem::take(&mut v.large_aging);
    drop(v);
    drop(idx_guard);
    if WATCH.load(Ordering::Relaxed) != 0 {
        wlog(format!("JDGC watch young end aging={} rem={} cap_promote={}", aging.len(), rem.len(), aging.len() >= AGING_CAP_N.load(Ordering::Relaxed) && young_incremental() && cap_promote()));
    }
    if h.allow_full_mark && aging.len() >= AGING_CAP_N.load(Ordering::Relaxed) && young_incremental() && cap_promote() {
        // Aging cap reached (high survival): survivors past the cap were
        // promoted and many point to aging ones, so `rem` holds about one
        // entry per promoted object (binary_trees with a 16 MB young space:
        // 362k entries, 14 ms to dedup in this pause, then ms-long remset
        // rescans in the next young pauses). Promote the aging objects too:
        // with no aging object left no old object needs remembering for
        // them, and `rem` (deferred bits, none set yet) is dropped.
        let st = crate::allocstats::ON.load(Ordering::Relaxed);
        for &p in aging.iter() {
            (*p).flags &= !GC_AGING;
            if st {
                crate::allocstats::promoted(p as usize);
            }
        }
        aging.clear();
        large_aging.clear();
        rem.clear();
    }
    if young_incremental() {
        // A bit is set exactly once per holder and entry type below. It is
        // also the duplicate test. Sorting the entire set first made this
        // stop grow as n log n under heavy mutation of old objects.
        let dbg = check_large_on();
        let mut kept = 0;
        for i in 0..rem.len() {
            #[cfg(target_arch = "x86_64")]
            if let Some(&q) = rem.get(i + 16) {
                core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>((q as usize & !1) as *const i8);
            }
            let e = rem[i];
            let bit = if e as usize & 1 != 0 { GC_CREM } else { GC_REM };
            let o = (e as usize & !1) as *mut Header;
            if bit == GC_CREM && (*o).flags & GC_MARK == 0 {
                // The holder itself aged last time. Its card may have
                // reached another aging value even if nothing reached the
                // holder. The young sweep is about to unmap that buffer.
                // Decide here, after the last root scan, not when scanning
                // the card (the holder can still turn black after that).
                continue;
            }
            if watched(o as usize) {
                wlog(format!("JDGC watch young end rem entry cards={} flags={:#x} kept={}", e as usize & 1, (*o).flags & 0xffff, (*o).flags & bit == 0));
            }
            if (*o).flags & bit != 0 {
                if dbg {
                    lock(&DBG_REM).1.insert(e as usize);
                }
                continue;
            }
            if dbg {
                lock(&DBG_REM).0.insert(e as usize);
            }
            (*o).flags |= bit;
            rem[kept] = e;
            kept += 1;
        }
        rem.truncate(kept);
    } else {
        // The one-pause path sets bits eagerly. Drop dead card holders
        // before publishing its remembered set for the same reason.
        rem.retain(|&p| p as usize & 1 == 0 || (*((p as usize & !1) as *mut Header)).flags & GC_MARK != 0);
    }
    let misc = tm.elapsed().as_nanos() as u64;
    h.stats.phase_ns[PH_MISC] += misc;
    if TRACE_NS.load(Ordering::Relaxed) != 0 && misc > TRACE_NS.load(Ordering::Relaxed) / 4 {
        eprintln!("JDGC trace   young end rem_ms={:.3} rem={} aging={} marked={}", misc as f64 / 1e6, rem.len(), aging.len(), marked);
    }
    young_finish(h, pz, aging, rem, marked, large_aging);
}

fn young_finish_reserve(h: &Heap, n: usize) -> u64 {
    if unage_lazy_on() && !h.cfg.verify { 0 } else { finish_cost_ns(n) }
}

/// Marking of a young collection is complete (world stopped): weak
/// processing, young sweep set-up, pacing.
/// `JDRUBY_GC_VERIFY_EVERY=n` (with `JDRUBY_GC_VERIFY`): verify every n-th
/// young collection only (soaks); full cycles are always verified.
fn verify_young_now() -> bool {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    static K: AtomicU64 = AtomicU64::new(0);
    let n = *N.get_or_init(|| std::env::var("JDRUBY_GC_VERIFY_EVERY").ok().and_then(|s| s.parse().ok()).unwrap_or(1).max(1));
    n == 1 || K.fetch_add(1, Ordering::Relaxed) % n == 0
}

unsafe fn young_finish(h: &mut Heap, pz: Pause, mut aging: Vec<*mut Header>, rem: Vec<*mut Header>, marked: u64, large_aging: Vec<usize>) {
    let n_aging = aging.len();
    let lazy = unage_lazy_on();
    if h.cfg.verify && verify_young_now() {
        verify(h, &pz.tg, "young");
    }
    if check_large_on() {
        check_large(h, &aging, &rem);
    }
    process_weak(h, true);

    let t_sw = Instant::now();
    let n_large = h.young_large.len();
    let n_ret = h.retired.len();
    let n_yb = h.young_blocks.len();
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
                h.freed_by_size[SIZE_CLASSES - 1] += 1;
                let sz = crate::heap::index_write().remove_large(p).unwrap_or(0);
                h.large_bytes -= sz;
                free_large(p, sz);
            }
        }
        // Aging: survivors seen for the first time stay young (an entry
        // without GC_AGING was made old meanwhile: `adopt_buffer`).
        if lazy {
            // gcx5 (`unage_lazy_on`): large aging survivors here (few; the
            // large-object lists need them now), the small ones are only
            // handed to `unage_headers`
            // A buffer found on the stack can be adopted and then retired
            // in this very cycle. No address in the deferred header or
            // bitmap pass may point into a released mapping. Swap from the
            // end so earlier positions stay valid, without walking all
            // small survivors while the world is stopped.
            for &i in large_aging.iter().rev() {
                let o = aging.swap_remove(i);
                let f = (*o).flags;
                debug_assert_ne!(f & GC_LARGE, 0);
                if f & GC_AGING != 0 {
                    (*o).flags = f & !(GC_MARK | GC_AGING);
                    h.young_large.push(o as usize);
                }
            }
            debug_assert!(h.aged_hdr >= h.aged_pending.len());
            let mut a = core::mem::ManuallyDrop::new(core::mem::take(&mut aging));
            let list = Vec::from_raw_parts(a.as_mut_ptr() as *mut usize, a.len(), a.capacity());
            if h.aged_pending.is_empty() {
                h.aged_pending = list;
                h.aged_hdr = 0;
            } else {
                h.aged_pending.extend_from_slice(&list);
            }
        }
        for (i, &p) in aging.iter().enumerate() {
            // gcx3: one header write per survivor, nearly all cache misses
            // (0.4-0.9 ms of the last pause for 12-25k survivors on Rails):
            // prefetch a few entries ahead
            #[cfg(target_arch = "x86_64")]
            if let Some(&q) = aging.get(i + 12) {
                core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(q as *const i8);
            }
            let _ = i;
            let f = (*p).flags;
            if f & GC_AGING == 0 {
                continue;
            }
            (*p).flags = f & !(GC_MARK | GC_AGING);
            if f & GC_LARGE != 0 {
                h.young_large.push(p as usize);
            } else if unage_list_on() {
                h.aged_pending.push(p as usize);
            } else {
                *aged_flag(block_of(p as usize)) = 1;
            }
        }
        if !lazy {
            // headers done here: nothing left for `unage_headers`
            h.aged_hdr = h.aged_pending.len();
        }
        // Replaced old buffers (`retire_buffer`): free the ones no
        // conservative root pinned and no card entry names (the remembered
        // sets were drained at pause start; `rem` entries carry GC_CREM).
        for p in core::mem::take(&mut h.retired) {
            let o = p as *mut Header;
            if (*o).flags & (GC_PINNED | GC_REM | GC_CREM) != 0 {
                h.retired.push(p);
                continue;
            }
            if finalize(o) {
                h.stats.finalized_objects += 1;
            }
            h.stats.freed_objects += 1;
            h.freed_by_size[SIZE_CLASSES - 1] += 1;
            let sz = crate::heap::index_write().remove_large(p).unwrap_or(0);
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
        h.sweep_aged = n_aging != 0 && !unage_list_on();
        h.sweep_full = false;
        h.trim_pending = true;
    });
    let sw = t_sw.elapsed().as_nanos() as u64;
    if TRACE_NS.load(Ordering::Relaxed) != 0 && sw > TRACE_NS.load(Ordering::Relaxed) / 4 {
        eprintln!("JDGC trace   young sweep-setup {:.3}ms young_large={n_large} retired={n_ret} young_blocks={n_yb} aging={n_aging}", sw as f64 / 1e6);
    }
    if !rem.is_empty() {
        timed(h, PH_MISC, |_| {
            let mut global = lock(&GLOBAL_REMSET);
            let entries = rem.into_iter().map(|p| p as usize);
            if global.is_empty() {
                *global = entries.collect();
            } else {
                global.extend(entries);
            }
        });
    }
    h.young_alloc = 0;
    h.young_large_alloc = 0;
    h.assist_large_y0 = 0;
    h.ext_at_gc = EXTERNAL.load(Ordering::Relaxed);
    h.gc_count += 1;
    h.stats.young_collections += 1;
    h.stats.last_marked = marked;
    // traced young objects that were not aged were promoted
    h.promoted_objs += marked.saturating_sub(n_aging as u64);
    h.stats.old_objects += marked.saturating_sub(n_aging as u64);
    h.stats.old_objects = h.stats.old_objects.saturating_sub(n_ret.saturating_sub(h.retired.len()) as u64);
    adapt_tenure(h, marked);
    pause_end(h, pz);
    if std::env::var_os("JDRUBY_GC_UNAGE_NOW").is_some() {
        // experiment: whole header pass right after the pause
        unage_headers(h, usize::MAX);
    }
    adapt_young_limit(h);
    // pacing: used lines as of the last sweep of every block (the young
    // blocks of this collection are counted as before their sweep)
    let ext = EXTERNAL.load(Ordering::Relaxed).max(0) as usize;
    let used = h.used_lines.max(0) as usize * LINE_SIZE + h.large_bytes;
    if !h.need_full && used.saturating_add(ext) > h.full_trigger.min(h.full_threshold) {
        h.need_full = true;
    }
    // old-space growth trigger (`JDRUBY_GC_OLD_FACTOR=<pct>`):
    // old space past pct% of the last cycle's live size starts a cycle
    let growing = h.high_survival && h.cfg.max_heap == usize::MAX && memlimit().is_none();
    let f = old_factor(growing);
    if f != 0 && !h.need_full && h.stats.full_collections > 0 {
        let live = (h.stats.live_bytes as usize).max(h.cfg.initial_heap / 4);
        if used > (live / 100).saturating_mul(f) {
            h.need_full = true;
        }
    }
    if memlog_on() {
        memlog(h, "young", &format!("marked={marked} aging={n_aging} tenure_all={}", h.tenure_all as u8));
    }
}

/// Kill switches of rt21's memory mechanisms: `JDRUBY_GC_<NAME>=0|1`
/// overrides `default`; `JDRUBY_GC_MEM2=0` turns them all off at once.
pub(crate) fn mem_switch(name: &str, default: bool) -> bool {
    if std::env::var("JDRUBY_GC_MEM2").map_or(false, |v| v == "0") {
        return false;
    }
    std::env::var(format!("JDRUBY_GC_{name}")).map_or(default, |v| v != "0")
}
/// Live size of a full cycle counts only the large objects it marked.
fn live_large_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| mem_switch("LIVE_LARGE", true))
}

/// Marking time a full-cycle slice adds per MB of large objects allocated
/// since the previous slice (`JDRUBY_GC_ASSIST_US_PER_MB`, default 125 us,
/// 0 = off; also off with `JDRUBY_GC_MEM2=0`), and the slice cap with it
/// (`JDRUBY_GC_ASSIST_CAP_US`, default 450: under the 500 us pause limit of
/// bench/gc/handback.sh; 1000 gave the same peak RSS).
fn assist_ns_per_mb() -> u64 {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        if !mem_switch("ASSIST", true) {
            return 0;
        }
        crate::env_ns("JDRUBY_GC_ASSIST_US_PER_MB").unwrap_or(125_000)
    })
}
/// gcx4: `JDRUBY_GC_RANGE_FAST=0` turns off the heap-word pre-pass of
/// `Visitor::scan_range`.
fn range_fast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_RANGE_FAST").as_deref() != Ok("0"))
}
/// gcx4: marking time a young slice gets per MB of large buffers allocated
/// since the previous slice (`JDRUBY_GC_YASSIST_US_PER_MB`, default 1000;
/// 0 or `JDRUBY_GC_YASSIST=0` = off) and its cap per slice
/// (`JDRUBY_GC_YASSIST_CAP_US`, default 8000; a slice ends as soon as marking is done, so pointer-free buffers cost nothing). Only allocations of >= 1 MB
/// since the last slice qualify, so ordinary programs keep the pause target.
fn young_assist_ns_per_mb() -> u64 {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        if std::env::var("JDRUBY_GC_YASSIST").as_deref() == Ok("0") {
            return 0;
        }
        crate::env_ns("JDRUBY_GC_YASSIST_US_PER_MB").unwrap_or(1_000_000)
    })
}
/// Large bytes allocated since the previous slice from which the assist
/// applies (`JDRUBY_GC_YASSIST_MIN_KB`, default 2048). With 1 MB the Rails
/// server qualified often (its ~1 MB String buffers): GC time per window
/// -35% and peak RSS -15 MB, but pause p99 1.3 -> 2.7 ms and p999 1.8 ->
/// 5.3 ms (lane, gcx4 b4), so the default stays above those.
fn young_assist_min() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| crate::env_kib("JDRUBY_GC_YASSIST_MIN_KB").unwrap_or(2048 << 10))
}
fn young_assist_cap_ns() -> u64 {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *N.get_or_init(|| crate::env_ns("JDRUBY_GC_YASSIST_CAP_US").unwrap_or(8_000_000))
}
fn assist_cap_ns() -> u64 {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *N.get_or_init(|| crate::env_ns("JDRUBY_GC_ASSIST_CAP_US").unwrap_or(450_000))
}

/// `JDRUBY_GC_MEMLOG=1`: one stderr line per young collection and per end
/// of a full sweep with the block heap's state (rt21 memory table).
pub(crate) fn memlog_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_MEMLOG").map_or(false, |v| v != "0"))
}
static MEMLOG_T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub(crate) unsafe fn memlog(h: &Heap, kind: &str, extra: &str) {
    let t0 = *MEMLOG_T0.get_or_init(Instant::now);
    let (mut free, mut released, mut young_b) = (0usize, 0usize, 0usize);
    for &b in h.blocks.iter() {
        if *list_state(b) == LS_FREE {
            free += 1;
            if *released_flag(b) == 2 {
                released += 1;
            }
        }
        if *young(b) != 0 {
            young_b += 1;
        }
    }
    let ylarge: usize = {
        let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
        h.young_large.iter().map(|p| idx.large.get(p).copied().unwrap_or(0)).sum()
    };
    let mb = |x: usize| x as f64 / 1048576.0;
    eprintln!(
        "JDGC memlog t={:.0}ms {kind} gc={} blocks_mb={:.1} free_mb={:.1} released_mb={:.1} young_blocks_mb={:.1} used_mb={:.1} large_mb={:.1} young_large_mb={:.1} retired={} live_mb={:.1} young_limit_kb={} promoted_objs={} need_full={} {extra}",
        t0.elapsed().as_secs_f64() * 1e3,
        h.gc_count,
        mb(h.blocks.len() * BLOCK_SIZE),
        mb(free * BLOCK_SIZE),
        mb(released * BLOCK_SIZE),
        mb(young_b * BLOCK_SIZE),
        mb(h.used_lines.max(0) as usize * LINE_SIZE),
        mb(h.large_bytes),
        mb(ylarge),
        h.retired.len(),
        mb(h.stats.live_bytes as usize),
        h.young_limit >> 10,
        h.promoted_objs,
        h.need_full as u8,
    );
}

fn old_factor(growing: bool) -> usize {
    static F: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    // default 200 (rt16 A/B, 12 interleaved runs, load ~40: binary_trees
    // CPU +1.8%, RSS 163 -> 142 MB, heap 119 -> 97 MB; 150 cost +5.4% CPU,
    // 250 saved only 12 MB); `JDRUBY_GC_OLD_FACTOR=0` disables.
    // rt21: default 150 (memory first). Rails server on the quiet lane,
    // interleaved: GC heap resident (mean over the load phase) 71-75 vs
    // 83-87 MB, peak RSS 270-282 vs 301-306 MB, GC time +7..9% (1604/1703
    // vs 1501/1557 ms per 20 s window), req/s unchanged. 200 restores the
    // old trade (`JDRUBY_GC_OLD_FACTOR=200`; `JDRUBY_GC_MEM2=0` too).
    F.get_or_init(|| {
        std::env::var("JDRUBY_GC_OLD_FACTOR").ok().and_then(|s| s.parse().ok())
            .or_else(|| (!mem_switch("OLD150", true)).then_some(200))
    }).unwrap_or(if growing { 250 } else { 150 })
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
    let allocated = h.stats.allocated_objects + crate::heap::FLUSHED_OBJECTS.load(Ordering::Relaxed);
    let objs = allocated.saturating_sub(h.young_objs0);
    h.young_objs0 = allocated;
    if off || h.cfg.stress || objs < 1024 {
        h.tenure_all = false;
        return;
    }
    if marked * 2 > objs && !h.tenure_block {
        h.tenure_all = true;
    } else if h.tenure_block {
        h.tenure_all = false;
    } else if marked * 4 < objs {
        h.tenure_all = false;
    }
}

/// Young space sizing by pause target: a young pause costs roughly roots +
/// remembered set + survivors, and survivors are bounded by the young size.
/// Shrink the young space when the last pause exceeded the target
/// (`Config::slice_ns`), grow it back (up to the configured size) when it was
/// well below.
///
/// Default (no `JDRUBY_GC_YOUNG_US`): sized by the young collector's CPU
/// share instead. Young pauses are bounded by slicing, except the fixed
/// root/stack scan, which does not shrink with the young space: reacting to
/// pause length shrank Rails' young space to 256-512 KB (2,705 young
/// collections in 20 s vs CRuby's 120; `JDRUBY_GC_YOUNG_US=3000` alone gave
/// +34% req/s). Per collection the cost is mostly roots + survivors, so the
/// share is pause time / wall time since the previous one: above
/// `young_cpu_pct()` the space grows x1.5, below a quarter of it it shrinks
/// x0.8 (memory), within [`young_min()`, configured max].
fn adapt_young_limit(h: &mut Heap) {
    if h.cfg.stress {
        return;
    }
    let mut max = crate::heap::young_limit_for(&h.cfg);
    if h.cfg.young_size == 0 {
        // rt24: a large live heap gets a young space up to its live size
        // (cap YOUNG_SCALE_CAP): young cost is survivor-proportional, so
        // fewer, equally short young collections (Rails: 8 -> 32 MB halved
        // GC time); small programs keep the 8 MB default.
        max = max.max((h.stats.live_bytes as usize).min(young_scale_cap()));
    }
    if let Some(lim) = memlimit() {
        // gcx5 soft memory limit: the young space is what is left of the
        // limit after everything else that is resident
        let rss = rss_bytes();
        if rss != 0 {
            let (cap, over) = memlimit_budget(lim, rss, h.young_limit);
            max = max.min(cap);
            if over && !h.over_limit {
                MEMLIMIT_HITS.fetch_add(1, Ordering::Relaxed);
            }
            h.over_limit = over;
            // old space grown 15% past the last live size while over the
            // limit: a full cycle is the only thing that can give memory back
            if over && !h.need_full && h.stats.full_collections > 0 {
                let live = (h.stats.live_bytes as usize).max(h.cfg.initial_heap / 4);
                let used = h.used_lines.max(0) as usize * LINE_SIZE + h.large_bytes;
                if used > (live / 100).saturating_mul(115) {
                    h.need_full = true;
                }
            }
        }
    }
    let now = Instant::now();
    let acc = core::mem::take(&mut h.young_gc_acc_ns);
    let prev = h.young_end.replace(now);
    if h.cfg.young_pause_ns == 0 {
        let min = young_min().min(max);
        let cur = h.young_limit.max(min) as f64;
        let next = match prev {
            Some(t) => {
                let span = now.duration_since(t).as_nanos().max(1) as f64;
                let share = acc as f64 * 100.0 / span;
                let target = young_cpu_pct();
                if share > target {
                    cur * 1.5
                } else if share < target / 4.0 {
                    cur * 0.8
                } else {
                    cur
                }
            }
            None => cur,
        };
        h.young_limit = ((next as usize).clamp(min, max) & !(BLOCK_SIZE - 1)).max(BLOCK_SIZE);
        aging_cap_scale(h.young_limit);
        return;
    }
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

/// Cap of the live-scaled young space: JDRUBY_GC_YOUNG_SCALE_KB (default
/// 32 MB; 0 = off, the fixed 8 MB maximum).
fn young_scale_cap() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| crate::env_kib("JDRUBY_GC_YOUNG_SCALE_KB").unwrap_or(32 << 20))
}

/// gcx5 `JDRUBY_GC_MEMLIMIT=<n>[k|m|g]` (plain number: MiB; unset or 0: no
/// limit): a soft limit on the resident memory of the whole process, in the
/// spirit of Go's GOMEMLIMIT. The collector cannot shrink what it does not
/// manage (code, the Rust heap), so it spends its own slack first: at each
/// young collection the next young space is capped at what is left of the
/// limit after the rest of the RSS (never under 1 MiB: `MEMLIMIT_MIN_YOUNG`),
/// and within 10% of the limit free blocks are returned as soon as the trim
/// hysteresis allows (`retain_blocks`) and a full cycle starts once old
/// space is 15% over its last live size. Soft: when live data alone exceeds
/// the limit the program keeps running, with more GC work.
pub(crate) fn memlimit() -> Option<usize> {
    static N: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *N.get_or_init(|| parse_memlimit(&std::env::var("JDRUBY_GC_MEMLIMIT").ok()?))
}
fn parse_memlimit(s: &str) -> Option<usize> {
    let s = s.trim().to_ascii_lowercase();
    let (num, sh) = match s.strip_suffix(['k', 'm', 'g']) {
        Some(n) => (n, if s.ends_with('k') { 10 } else if s.ends_with('m') { 20 } else { 30 }),
        None => (s.as_str(), 20),
    };
    // A shift silently truncates high bits even in debug builds. Treat an
    // unrepresentable limit like other malformed settings.
    num.trim().parse::<usize>().ok().filter(|&n| n != 0)?.checked_mul(1 << sh)
}
const MEMLIMIT_MIN_YOUNG: usize = 1 << 20;
/// The nursery just collected is resident and can be reused. Only the
/// remaining RSS counts against the budget for the next nursery.
fn memlimit_budget(limit: usize, rss: usize, nursery: usize) -> (usize, bool) {
    let non_young = rss.saturating_sub(nursery);
    (limit.saturating_sub(non_young).max(MEMLIMIT_MIN_YOUNG), rss >= limit - limit / 10)
}

#[test]
fn memlimit_parsing_and_nursery_budget() {
    const MB: usize = 1 << 20;
    for s in ["128", " 128 M ", "131072k"] {
        assert_eq!(parse_memlimit(s), Some(128 * MB));
    }
    assert_eq!(parse_memlimit("1G"), Some(1024 * MB));
    for s in ["", "0", "0m", "-1g", "128mb"] {
        assert_eq!(parse_memlimit(s), None);
    }
    assert_eq!(parse_memlimit(&format!("{}g", (usize::MAX >> 30) + 1)), None);
    assert_eq!(memlimit_budget(100 * MB, 89 * MB, 8 * MB), (19 * MB, false));
    assert_eq!(memlimit_budget(100 * MB, 90 * MB, 8 * MB), (18 * MB, true));
    assert_eq!(memlimit_budget(100 * MB, 105 * MB, 8 * MB), (3 * MB, true));
    assert_eq!(memlimit_budget(100 * MB, 120 * MB, 8 * MB), (MB, true));
    assert_eq!(memlimit_budget(100 * MB, MB, 8 * MB), (100 * MB, false));
}

/// Times the process came within 10% of `JDRUBY_GC_MEMLIMIT`.
pub(crate) static MEMLIMIT_HITS: AtomicU64 = AtomicU64::new(0);
/// Resident set size of the process in bytes (0 if unknown).
fn rss_bytes() -> usize {
    let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    s.split_ascii_whitespace().nth(1).and_then(|p| p.parse::<usize>().ok()).unwrap_or(0) * 4096
}

/// Smallest adaptive young space (`JDRUBY_GC_YOUNG_MIN_KB`, default 2 MB).
fn young_min() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| crate::env_kib("JDRUBY_GC_YOUNG_MIN_KB").unwrap_or(2 << 20))
}
/// Young-collection CPU share the young space is sized for
/// (`JDRUBY_GC_YOUNG_CPU_PCT`, default 2%).
fn young_cpu_pct() -> f64 {
    static N: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("JDRUBY_GC_YOUNG_CPU_PCT").ok().and_then(|s| s.parse::<f64>().ok()).unwrap_or(2.0))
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

/// `Config::young_age` (JDRUBY_GC_AGE): young survivals before promotion
/// minus one, 1..=4 (set by `init`).
pub(crate) static YOUNG_AGE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(1);

/// Kinds a concurrent marker may trace (`set_kind_concurrent`): bit k of
/// word k / 64. Default: Object 1, String 5, Array 7, Hash 8, Float 9,
/// Bignum 10, Range 11, Proc 12, Env 13, Exception 16, Internal 23.
static CONC_KINDS: [AtomicU64; 4] = [
    AtomicU64::new((1 << 1) | (1 << 5) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11) | (1 << 12) | (1 << 13) | (1 << 16) | (1 << 23)),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
pub(crate) fn set_kind_concurrent(kind: u8, ok: bool) {
    let (w, b) = ((kind >> 6) as usize, 1u64 << (kind & 63));
    if ok {
        CONC_KINDS[w].fetch_or(b, Ordering::Relaxed);
    } else {
        CONC_KINDS[w].fetch_and(!b, Ordering::Relaxed);
    }
}
/// A concurrent marker may trace `p` (not a frame object, kind listed).
#[inline]
pub(crate) unsafe fn conc_safe(p: *mut Header) -> bool {
    let f = core::ptr::read_volatile(&(*p).flags);
    let k = (f & 0xff) as usize;
    f & crate::FL_STACK == 0 && CONC_KINDS[k >> 6].load(Ordering::Relaxed) & (1u64 << (k & 63)) != 0
}

/// Concurrent marker body (conc.rs `marker_loop`): trace `stack` (ready:
/// handed over by a pause, which was a handshake) and `ranges` until the
/// work is done or `conc::STOP`. Objects this marker marks wait in
/// `v.stack` until the next process-wide fence (conc.rs, "store/mark
/// ordering"). Returns the unfinished grey objects and ranges, the grey
/// objects only a pause may trace, and the number traced.
pub(crate) unsafe fn conc_mark(stack: Vec<usize>, ranges: Vec<(usize, usize)>, rng: &mut u64) -> (Vec<usize>, Vec<(usize, usize)>, Vec<usize>, u64, Vec<usize>) {
    use crate::conc::{fence, stress, stress_point, STOP};
    let mut guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*guard, false, Vec::new());
    v.split = true;
    v.conc = true;
    v.ranges = ranges;
    let st = stress();
    let mut ready: Vec<*mut Header> = stack.into_iter().map(|a| a as *mut Header).collect();
    let mut n = 0u64;
    let mut tick = 0u32;
    'out: loop {
        while let Some(p) = ready.pop() {
            if !conc_safe(p) {
                v.deferred.push(p);
                continue;
            }
            v.cur = p;
            trace_obj(p, &mut v);
            v.cur = core::ptr::null_mut();
            v.work = 0;
            n += 1;
            tick += 1;
            if tick & 63 == 0 {
                if st {
                    stress_point(rng);
                }
                if STOP.load(Ordering::Relaxed) {
                    break 'out;
                }
                if tick >= 2048 || crate::heap::INDEX_WRITERS.load(Ordering::Relaxed) != 0 {
                    // let index writers (large allocations, new chunks) in
                    tick = 0;
                    drop(guard);
                    // let a waiting writer through before reading again
                    let mut spins = 0u32;
                    while crate::heap::INDEX_WRITERS.load(Ordering::Relaxed) != 0 && spins < 200_000 {
                        if spins < 64 {
                            core::hint::spin_loop();
                        } else {
                            std::thread::yield_now();
                        }
                        spins += 1;
                    }
                    guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
                    v.idx = &*guard;
                }
            }
        }
        if v.stack.is_empty() {
            if STOP.load(Ordering::Relaxed) {
                break;
            }
            if !v.ranges.is_empty() {
                let mut b = Budget { deadline: None, work: 4096, tick: 0 };
                v.scan_range(&mut b);
                continue;
            }
            if v.ranges_fresh.is_empty() {
                break;
            }
        }
        if st {
            stress_point(rng);
        }
        // objects marked and buffer slices found since the last fence
        // (rt24: not under the index read lock: membarrier takes ~0.4 ms
        // and heap growth waited for it)
        drop(guard);
        let ordered = fence();
        guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
        v.idx = &*guard;
        if !ordered {
            // No marker may consume these entries. The next pause takes
            // the queue back and supplies the synchronization instead.
            break;
        }
        core::mem::swap(&mut ready, &mut v.stack);
        v.ranges.append(&mut v.ranges_fresh);
    }
    v.cur = core::ptr::null_mut();
    drop(guard);
    if !v.stack.is_empty() || !v.ranges_fresh.is_empty() {
        // Handed back as ready only on success. On failure, fence()
        // disables marker dequeue before this work is published.
        let _ = fence();
    }
    let mut rest: Vec<usize> = ready.into_iter().map(|p| p as usize).collect();
    rest.extend(v.stack.drain(..).map(|p| p as usize));
    let mut ranges = core::mem::take(&mut v.ranges);
    ranges.append(&mut v.ranges_fresh);
    let deferred: Vec<usize> = v.deferred.drain(..).map(|p| p as usize).collect();
    let fresh: Vec<usize> = v.fresh.drain(..).map(|p| p as usize).collect();
    drop(v);
    (rest, ranges, deferred, n, fresh)
}

/// Concurrent clearing (conc.rs marker threads): drop the cycle marks of
/// `blocks` and `large` while mutators run. Same effect as the clearing
/// slices (`clear_block`; mutators ran between those too), with atomic
/// writes: the mark bitmap words are swapped to zero, header GC bits
/// cleared with an atomic AND on byte 1 (mutators set `GC_REM`/`GC_CREM`
/// atomically and never write byte 1 otherwise). Returns the part not done
/// when `conc::STOP` was seen.
/// Debug: 1 = clearing handed to markers, 2 = marking started.
pub(crate) static CONC_PHASE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
pub(crate) unsafe fn conc_clear(mut blocks: Vec<usize>, mut large: Vec<usize>) -> (Vec<usize>, Vec<usize>) {
    use crate::conc::STOP;
    use core::sync::atomic::AtomicU8;
    const CLR_SMALL: u8 = !(((GC_MARK | GC_REM) >> 8) as u8);
    const CLR_LARGE: u8 = !(((GC_MARK | GC_REM | GC_CREM) >> 8) as u8);
    while let Some(p) = large.pop() {
        AtomicU8::from_ptr((p as *mut u8).add(1)).fetch_and(CLR_LARGE, Ordering::AcqRel);
        let sz = INDEX.read().unwrap_or_else(|e| e.into_inner()).large.get(&p).copied().unwrap_or(0);
        let n = (sz + (1 << crate::heap::CARD_SHIFT) - 1) >> crate::heap::CARD_SHIFT;
        core::ptr::write_bytes(crate::heap::cards_of(p), 0, n);
        if STOP.load(Ordering::Relaxed) {
            return (blocks, large);
        }
    }
    while let Some(b) = blocks.pop() {
        if CONC_PHASE.load(Ordering::SeqCst) != 1 {
            eprintln!("JDGC conc: clearing block {b:#x} while phase={} (marking started)\n{}", CONC_PHASE.load(Ordering::SeqCst), std::backtrace::Backtrace::force_capture());
            std::process::abort();
        }
        for wi in 0..(BLOCK_SIZE / GRANULE / 64) {
            let wp = AtomicU64::from_ptr((b + OFF_MARK_BM + wi * 8) as *mut u64);
            if wp.load(Ordering::Relaxed) == 0 {
                continue;
            }
            let mut w = wp.swap(0, Ordering::AcqRel);
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                AtomicU8::from_ptr((b + g * GRANULE + 1) as *mut u8).fetch_and(CLR_SMALL, Ordering::AcqRel);
            }
        }
        if STOP.load(Ordering::Relaxed) {
            return (blocks, large);
        }
    }
    (blocks, large)
}

/// Grey objects + range units above which a concurrent slice hands the
/// barrier's delta to the markers instead of draining it in the pause
/// (`JDRUBY_GC_CONC_DRAIN`, default 2048; at most 8 such handovers per
/// cycle, counted in `CONC_BIG`, then slices drain as usual).
static CONC_BIG: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
fn conc_drain_max() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("JDRUBY_GC_CONC_DRAIN").ok().and_then(|s| s.parse().ok()).unwrap_or(2048))
}

/// Concurrent cycles: queue remembered objects for the markers instead of
/// retracing them in the pause (dirty cards become ranges, as in a slice).
unsafe fn retrace_push(v: &mut Visitor, remset: &[usize]) {
    for &e in remset {
        PAUSE_REMSET.fetch_add(1, Ordering::Relaxed);
        if e & 1 == 0 {
            let p = e as *mut Header;
            (*p).flags &= !GC_REM;
            v.stack.push(p);
        } else {
            scan_cards(v, e & !1);
        }
    }
    v.work = 0;
}

/// Concurrent cycles, in a pause: trace the grey objects markers may not
/// (`conc_safe`) until only safe ones are left or the budget is spent
/// (frame objects always: their frame may be gone by the next pause).
/// Returns the unsafe ones left for a later pause.
unsafe fn stw_filter(v: &mut Visitor, b: &mut Budget, marked: &mut u64) -> Vec<usize> {
    let mut keep = Vec::with_capacity(v.stack.len());
    let mut left = Vec::new();
    let mut out = false;
    while let Some(p) = v.stack.pop() {
        if conc_safe(p) {
            keep.push(p);
            continue;
        }
        if out && (*p).flags & crate::FL_STACK == 0 {
            left.push(p as usize);
            continue;
        }
        *marked += 1;
        v.cur = p;
        trace_obj(p, v);
        v.cur = core::ptr::null_mut();
        let w = core::mem::take(&mut v.work);
        out |= b.spend(1 + w / 8);
    }
    v.stack = keep;
    left
}

/// Start a full cycle (world stopped by the caller's pause).
unsafe fn cycle_begin(h: &mut Heap) {
    timed(h, PH_LAZY_SWEEP, |h| finish_sweep(h));
    h.stats.last_marked = 0;
    // the cycle sweeps replaced buffers like any unreachable object
    h.retired.clear();
    h.retired_cycle.clear();
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let large: Vec<usize> = idx.large.keys().copied().collect();
    drop(idx);
    h.cycle = Cycle::Clearing { blocks: h.blocks.clone(), next: 0, large };
    FULL_STARTS.fetch_add(1, Ordering::Relaxed);
    CONC_BIG.store(0, Ordering::Relaxed);
    h.cycle_start_alloc = h.young_alloc;
    h.cycle_start_large = h.young_large_alloc;
    h.assist_large0 = h.young_large_alloc;
    h.old_at_cycle = h.used_lines.max(0) as usize * LINE_SIZE + h.large_bytes;
    if memlog_on() {
        memlog(h, "full_start", "");
    }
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

/// A stream of small objects can publish more references per block
/// than marking drains in one slice. After a whole heap goal of new
/// allocations, schedule slices within a block. Keep the normal budget
/// and discount large buffers just as the runaway detector does.
pub(crate) fn short_refills(h: &Heap) -> bool {
    matches!(h.cycle, Cycle::Marking { .. })
        && runaway_bytes(
            h.young_alloc.saturating_sub(h.cycle_start_alloc),
            h.young_large_alloc.saturating_sub(h.cycle_start_large),
        ) >= h.full_threshold.max(h.young_limit.saturating_mul(4)).max(1)
}

/// One bounded step of the full cycle. Returns true when the cycle ended.
unsafe fn cycle_step(h: &mut Heap, tg: &Threads, b: &mut Budget, pz_kind: &mut u8) -> bool {
    if let Cycle::Clearing { .. } = h.cycle {
        *pz_kind = P_CLEAR;
        let t = Instant::now();
        let mut finished = false;
        // Concurrent marking: the markers drop the marks too (`conc_clear`);
        // what they did not finish comes back here (and is done in this
        // pause when it assists a runaway mutator or must finish).
        let cc = crate::conc::on() && crate::conc::clear_on() && !crate::conc::ASSIST.swap(false, Ordering::Relaxed) && !(b.deadline.is_none() && b.work == usize::MAX);
        let (cb, cl) = crate::conc::take_clear();
        if let Cycle::Clearing { blocks, next, large } = &mut h.cycle {
            blocks.extend(cb);
            large.extend(cl);
            if cc && (*next < blocks.len() || !large.is_empty()) {
                let rest: Vec<usize> = blocks.drain(*next..).collect();
                CONC_PHASE.store(1, Ordering::SeqCst);
                crate::conc::give_clear(rest, core::mem::take(large));
                h.stats.phase_ns[PH_CLEAR] += t.elapsed().as_nanos() as u64;
                return false;
            }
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
        CONC_PHASE.store(2, Ordering::SeqCst);
        // Marking starts: remembered objects of before are meaningless now
        // (every REM bit was cleared with the marks). With concurrent
        // clearing a mutator may have set GC_REM / GC_CREM right after a
        // marker cleared the object (its barrier read the old GC_MARK): the
        // entries are dropped here, so their bits must go too, or the object
        // is never remembered again once it is marked.
        {
            let entries = take_remsets(h, tg, false);
            let idx = INDEX.read().unwrap_or_else(|err| err.into_inner());
            for e in entries {
                // Never write through a remembered address without checking
                // it still names an allocation. A tagged entry must be a
                // large object's start, even if the address has been reused.
                let addr = e & !1;
                let valid = if e & 1 != 0 {
                    idx.large.contains_key(&addr)
                } else {
                    idx.find(addr, false).is_some()
                };
                if valid {
                    (*(addr as *mut Header)).flags &= !(if e & 1 == 0 { GC_REM } else { GC_CREM });
                } else if h.cfg.verify || CHECK.load(Ordering::Relaxed) {
                    eprintln!("JDGC verify: stale remembered entry {e:#x} at full mark");
                    std::process::abort();
                }
            }
        }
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
        if crate::conc::on() {
            // concurrent marking: from now on allocation is fresh (conc.rs
            // FRESH); the rest of every open TLAB region counts as fresh
            crate::conc::FRESH.store(true, Ordering::SeqCst);
            for &r in tg.list.iter() {
                crate::heap::tag_fresh_tlab(&(*r).tlab);
            }
            // the markers take the grey objects now
            let mut m = 0u64;
            let left = stw_filter(&mut v, &mut Budget::new(h.cfg.slice_ns, usize::MAX), &mut m);
            h.stats.last_marked += m;
            let st: Vec<usize> = v.stack.drain(..).map(|p| p as usize).collect();
            check_header_marks_at(h, "marking start (before give)");
            crate::conc::give(st, core::mem::take(&mut v.ranges), left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: 0, roots_pending };
            return false;
        }
        h.cycle = Cycle::Marking { stack: core::mem::take(&mut v.stack), ranges: core::mem::take(&mut v.ranges), attempts: 0, roots_pending };
        return false;
    }
    let (mut stack, mut ranges, attempts, mut roots_pending) = match core::mem::replace(&mut h.cycle, Cycle::Idle) {
        Cycle::Marking { stack, ranges, attempts, roots_pending } => (stack, ranges, attempts, roots_pending),
        _ => return true,
    };
    *pz_kind = P_SLICE;
    // Concurrent marking (conc.rs): take the markers' work back. This slice
    // then traces in the pause only what markers may not (`stw_filter`)
    // and tries termination when nothing is grey, unless it assists a
    // runaway mutator or must finish (unbounded budget): those drain here.
    let (cs, cr, cstw, cm) = crate::conc::take();
    let cfresh = crate::conc::take_fresh();
    check_header_marks_at(h, "slice start (markers stopped)");
    stack.extend(cs.into_iter().map(|a| a as *mut Header));
    stack.extend(cstw.into_iter().map(|a| a as *mut Header));
    ranges.extend(cr);
    h.stats.last_marked += cm;
    let conc = crate::conc::on() && !crate::conc::ASSIST.swap(false, Ordering::Relaxed) && !(b.deadline.is_none() && b.work == usize::MAX);
    let idx_guard = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let mut v = Visitor::new(&*idx_guard, false, stack);
    v.split = true;
    v.ranges = ranges;
    v.evac = !h.evac_blocks.is_empty();
    v.stw = h.evac_stw;
    for a in cfresh {
        // initialised by now (this is a pause): marked and traced as usual
        v.visit_value(Value(a as u64));
    }
    if !h.evac_stw {
        // non-heap slots of earlier pauses may be stale
        h.evac_nh.clear();
    }
    let mut marked = 0u64;
    // barrier buffers: retrace black objects that received white references
    let remset = timed(h, PH_REMSET, |h| take_remsets(h, tg, false));
    if conc {
        timed(h, PH_REMSET, |_| retrace_push(&mut v, &remset));
    } else {
        timed(h, PH_REMSET, |_| retrace(&mut v, &remset));
    }
    v.epoch = full_epoch(h);
    v.root_quota = root_quota_for(h, b);
    if roots_pending {
        timed(h, PH_ROOTS, |_| scan_providers(&mut v));
        roots_pending = core::mem::take(&mut v.roots_incomplete);
    }
    // (concurrent: the markers are out of work, so what is grey now is the
    // barrier's delta since the last slice: a big one goes back to the
    // markers at once, a small one is drained here within the budget and
    // the rest goes back below)
    let big = conc && crate::conc::delta_on() && CONC_BIG.load(Ordering::Relaxed) < 8 && v.stack.len() + 16 * v.ranges.len() > conc_drain_max();
    if big {
        CONC_BIG.fetch_add(1, Ordering::Relaxed);
    }
    let mut done = !big && timed(h, PH_MARK, |_| v.drain(b, &mut marked)) && !roots_pending;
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
        if conc {
            // grey objects markers may not trace: some now, the rest later
            let mut m = 0u64;
            let left = stw_filter(&mut v, &mut Budget::new(50_000, usize::MAX), &mut m);
            h.stats.last_marked += m;
            let st: Vec<usize> = v.stack.drain(..).map(|p| p as usize).collect();
            let rg = core::mem::take(&mut v.ranges);
            drop(v);
            check_header_marks_at(h, "slice end (before give)");
            crate::conc::give(st, rg, left);
            h.cycle = Cycle::Marking { stack: Vec::new(), ranges: Vec::new(), attempts: attempts + u32::from(tried_term), roots_pending };
            return false;
        }
        let (st, rg) = (core::mem::take(&mut v.stack), core::mem::take(&mut v.ranges));
        drop(v);
        h.cycle = Cycle::Marking { stack: st, ranges: rg, attempts: attempts + u32::from(tried_term), roots_pending };
        return false;
    }
    drop(v);
    drop(idx_guard);
    *pz_kind = P_TERM;
    crate::conc::finish(conc);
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
    if budget == 0 || h.cfg.evac_pct == 0 || crate::conc::on() {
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
        retire(h, tg, &mut (*r).tlab);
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
        if next_hole(t, size, LINES) {
            continue;
        }
        let b = match pop_list(&mut h.recyclable, LS_RECYCLABLE).or_else(|| pop_list(&mut h.dense, LS_DENSE)).or_else(|| pop_list(&mut h.free, LS_FREE)) {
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
            // (rt24: FL_FINALIZE objects flag the target block too)
            if FINALIZE[k].load(Ordering::Relaxed) != 0 || f & jdruby_abi::FL_FINALIZE != 0 {
                *fin_flag(db) = 1;
                fin_line_set(db, d);
            }
            let nh = d as *mut Header;
            (*nh).flags = f | GC_MARK;
            let mv = MOVED[k].load(Ordering::Relaxed);
            if mv != 0 {
                core::mem::transmute::<usize, MoveFn>(mv)(p, nh);
            }
            // close_tlab records the destination. Drop the old copy from
            // occupancy now, without charging it as a freed allocation.
            (*size_counts(b))[size_class(size / GRANULE)] -= 1;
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

/// Diagnostics: line mark values seen by `mark_conc` (0, 1, fresh, other).
pub(crate) static CONC_LM: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Concurrent cycles under `JDRUBY_GC_VERIFY` (main 25069): every block
/// object marked in the bitmap must carry `GC_MARK` in its header (pauses
/// and markers set both, bitmap first; evacuation, which marks candidates
/// in the bitmap only, is off with markers). A header without it lost the
/// mark to a plain read-modify-write of its flags by mutator code during
/// concurrent marking (use `fl_set` / `fl_clear` / `set_kind_bits`).
/// Debug (`JDRUBY_GC_CONC_CHECK`): objects marked by markers in this cycle:
/// header before the mark, header right after it.
static CONC_SEEN: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<usize, (u64, u64)>>> = std::sync::LazyLock::new(Default::default);
fn conc_check_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_CONC_CHECK").as_deref() == Ok("1"))
}
static CHECK_WHERE: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");
unsafe fn check_header_marks_at(h: &Heap, at: &'static str) {
    if conc_check_on() {
        let prev = core::mem::replace(&mut *lock(&CHECK_WHERE), at);
        if std::env::var_os("JDRUBY_GC_CONC_CHECK_TRACE").is_some() {
            eprintln!("JDGC conc check at {at} (previous {prev})");
        }
        check_header_marks(h);
    }
}
unsafe fn check_header_marks(h: &Heap) {
    let mut bad: Vec<usize> = Vec::new();
    let mut n = 0usize;
    for &b in h.blocks.iter() {
        for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
            let s = *((b + OFF_START_BM + wi * 8) as *const u64);
            let m = *((b + OFF_MARK_BM + wi * 8) as *const u64);
            let mut w = s & m;
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                let p = (b + g * GRANULE) as *mut Header;
                n += 1;
                if (*p).flags & GC_MARK == 0 && !is_fwd(p) && bad.len() < 20 {
                    bad.push(p as usize);
                }
            }
        }
    }
    if !bad.is_empty() {
        eprintln!("JDGC verify (concurrent): last check passed at {:?}", *lock(&CHECK_WHERE));
        eprintln!("JDGC verify (concurrent): mark_conc line marks seen {:?}", CONC_LM.iter().map(|a| a.load(Ordering::Relaxed)).collect::<Vec<_>>());
        eprintln!("JDGC verify (concurrent): {} of {n} marked objects lost GC_MARK in their header (a non-atomic header write during concurrent marking; use jdruby_gc::fl_set/fl_clear/set_kind_bits)", bad.len());
        for &p in bad.iter() {
            let b = block_of(p);
            if let Some((f0, f1)) = lock(&CONC_SEEN).get(&p).copied() {
                eprintln!("    marked by a marker: header before {f0:#x}, after {f1:#x}");
            } else {
                eprintln!("    not marked by a marker (pause)");
            }
            eprintln!(
                "  {p:#x} flags={:#x} line_mark={} block_young={} = {}",
                (*(p as *const Header)).flags,
                *line_marks(b).add((p - b) / LINE_SIZE),
                *young(b),
                describe_obj(p as u64)
            );
        }
        std::process::abort();
    }
}

/// Marking is complete (world stopped): weak processing and lazy full sweep.
unsafe fn cycle_finish(h: &mut Heap, tg: &Threads) {
    crate::conc::fresh_end();
    if conc_check_on() {
        lock(&CONC_SEEN).clear();
    }
    for &r in tg.list.iter() {
        retire(h, tg, &mut (*r).tlab);
    }
    let _ = lock(&GLOBAL_REMSET).drain(..).count();
    let moving = !h.evac_blocks.is_empty();
    if moving {
        h.stats.compact_count += 1;
        timed(h, PH_EVAC, |h| evacuate(h));
    }
    h.evac_stw = false;
    if h.cfg.verify {
        // Evacuation candidates carry only bitmap marks until evacuate()
        // has updated both moved objects and survivors that stayed behind.
        check_header_marks(h);
        verify(h, tg, "full");
    }
    process_weak(h, false);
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
        h.dense.clear();
        h.young_blocks.clear();
        h.young_large.clear();
        h.sweep = h.blocks.clone();
        wake_sweepers();
        let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
        h.sweep_large = idx.large.keys().copied().collect();
        h.cycle_live_large = idx.large.iter().filter(|(&p, _)| (*(p as *mut Header)).flags & GC_MARK != 0).map(|(_, &s)| s).sum();
        drop(idx);
        h.sweep_full = true;
        h.sweep_aged = moving || crate::conc::on();
        h.sweep_live_lines = 0;
        h.trim_pending = true;
    });
    h.cycle_alloc = h.young_alloc.saturating_sub(h.cycle_start_alloc);
    h.young_alloc = 0;
    h.young_large_alloc = 0;
    h.assist_large_y0 = 0;
    h.ext_at_gc = EXTERNAL.load(Ordering::Relaxed);
    h.need_full = false;
    h.gc_count += 1;
    h.ext_at_full = h.ext_at_gc;
    h.full_allocated = h.stats.allocated_objects + crate::heap::FLUSHED_OBJECTS.load(Ordering::Relaxed);
    // A full mark retires all TLABs. Counting those same allocations
    // against the next young survival ratio can switch tenuring off
    // mid-build and force a mass promotion in the next terminal pause.
    h.young_objs0 = h.full_allocated;
    h.stats.full_collections += 1;
    FULL_STARTS.fetch_add(1, Ordering::Relaxed);
}

/// Allocation-driven GC work (caller holds the heap lock, from the slow path).
pub unsafe fn on_slow_path(h: &mut Heap) {
    if h.in_gc || h.disabled {
        return;
    }
    let ext = (EXTERNAL.load(Ordering::Relaxed) - h.ext_at_gc).max(0) as usize;
    if h.cfg.stress {
        h.in_gc = true;
        let _guard = InGc(h as *mut Heap);
        if !matches!(h.cycle, Cycle::Idle) {
            slice(h, Budget::new(u64::MAX / 4, 200));
        } else if h.allow_full_mark && h.gc_count % 4 == 3 {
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
        // A long full sweep must keep up even on a thread receiving
        // whole blocks. Keep the deadline and allow up to 16 blocks
        // when the queue is large, with a clock check every four.
        let work = if h.sweep_full && h.sweep.len() >= 4096 { 1024 } else { 256 };
        sweep_some(h, &mut Budget::new(50_000, work));
        unage_headers(h, 1024);
    } else if !h.aged_pending.is_empty() {
        // A helper may have swept the last block. Header writes and
        // bitmap updates both run in batches on allocating threads.
        unage_headers(h, 1024);
        unage_bitmaps(h, 1024);
    }
    match h.cycle {
        Cycle::Idle => {
            if h.young_alloc.saturating_add(ext) < h.young_limit {
                return;
            }
            if !h.sweep.is_empty() || !h.sweep_large.is_empty() {
                // collections wait for the sweep; sweep harder meanwhile
                if h.young_alloc < h.young_limit.saturating_mul(4) {
                    sweep_some(h, &mut Budget::new(h.cfg.slice_ns, usize::MAX));
                    return;
                }
                h.stats.forced_sweeps += 1;
                finish_sweep(h);
            }
            if !h.aged_pending.is_empty() {
                // gcx5: the header pass of `unage_lazy_on` was still going
                // chunk by chunk: finish it and the bitmap pass before any
                // collection starts
                unage_pending(h);
            }
            h.in_gc = true;
            let _guard = InGc(h as *mut Heap);
            if h.need_full && h.allow_full_mark {
                let pz = pause_begin(h, P_CLEAR);
                cycle_begin(h);
                let mut k = P_CLEAR;
                let mut b = Budget::new(h.cfg.slice_ns, usize::MAX);
                cycle_step(h, &pz.tg, &mut b, &mut k);
                pause_end(h, pz);
                h.next_slice = h.young_alloc.saturating_add(h.cfg.slice_bytes);
            } else {
                // the assist counts large buffers allocated DURING the
                // collection, not everything since the previous one (that
                // gave every Rails collection an 8 ms second slice: pause
                // p99 1.3 -> 2.7 ms, gcx4 b4/b5 lane)
                h.assist_large_y0 = h.young_large_alloc;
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
            let mut b = if run > lim.saturating_mul(RUNAWAY_HARD) {
                Budget::unlimited()
            } else if run > lim.saturating_mul(4) && young_incremental() && !h.cfg.stress {
                Budget::new(runaway_ns(young_budget_ns(h), run / lim), usize::MAX)
            } else {
                young_budget(h)
            };
            // gcx4: large-allocation assist of young slices. Large buffers
            // count 1/8 in `runaway_bytes`, so a program that allocates
            // mostly multi-MB buffers got one ~300 us slice per buffer while
            // each new buffer added more to scan than a slice marks: the
            // young collection never ended and nothing was freed
            // (bench/micro/array_sparse.rb: 229 MB allocated, 0 collections
            // completed, peak 255 MB vs CRuby 91). The slice that follows
            // large allocations now gets marking time in proportion to them
            // (the allocation itself costs the mutator more: page faults).
            let large_new = h.young_large_alloc.saturating_sub(h.assist_large_y0);
            h.assist_large_y0 = h.young_large_alloc;
            let per_mb = young_assist_ns_per_mb();
            if per_mb != 0 && large_new >= young_assist_min() && young_incremental() && !h.cfg.stress && b.deadline.is_some() {
                let extra = (large_new as u64 >> 10).saturating_mul(per_mb) / 1024;
                let ns = young_budget_ns(h).saturating_add(extra).min(young_assist_cap_ns());
                if ns > young_budget_ns(h) {
                    b = Budget::new(ns.max(runaway_ns(young_budget_ns(h), run / lim)), usize::MAX);
                }
            }
            if TRACE_NS.load(Ordering::Relaxed) != 0 && run > lim.saturating_mul(4) {
                eprintln!("JDGC trace   young runaway run_kb={} lim_kb={} hard={}", run >> 10, lim >> 10, run > lim.saturating_mul(RUNAWAY_HARD));
            }
            young_slice(h, b);
        }
        _ => {
            // concurrent marking: markers out of work = slice now (it drains
            // the barrier's delta and attempts termination)
            let conc_idle = crate::conc::on() && !crate::conc::working();
            if h.young_alloc < h.next_slice && !conc_idle {
                return;
            }
            if crate::conc::on() {
                // otherwise a slice only when the mutator runs away from
                // the markers (it then drains in mutator time, as before)
                let during = h.young_alloc - h.cycle_start_alloc;
                let quarter = (h.full_threshold / 4).max(h.young_limit).max(1);
                let run = runaway_bytes(during, h.young_large_alloc - h.cycle_start_large);
                let runaway = run > quarter.saturating_mul(8);
                if !runaway && crate::conc::working() {
                    return;
                }
                crate::conc::ASSIST.store(runaway, Ordering::Relaxed);
                if runaway {
                    crate::conc::ASSISTS.fetch_add(1, Ordering::Relaxed);
                }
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
            let mut ns = if run > quarter.saturating_mul(RUNAWAY_HARD * 2) {
                u64::MAX / 4
            } else if run > quarter.saturating_mul(8) {
                runaway_ns(h.cfg.slice_ns, run / quarter / 2)
            } else {
                h.cfg.slice_ns
            };
            // Large-allocation assist: big buffers allocated since the last
            // slice pay marking time in proportion (`assist_ns_per_mb`,
            // capped). Without it a program that allocates mostly large
            // buffers gets one 300 us slice per buffer, so a cycle ran for
            // most of the program (hash_ops 17..609 ms, 26 slices; array_ops
            // 120 ms) while no young collection can free anything.
            let per_mb = assist_ns_per_mb();
            let large_new = h.young_large_alloc.saturating_sub(h.assist_large0);
            h.assist_large0 = h.young_large_alloc;
            if per_mb != 0 && large_new != 0 && ns < u64::MAX / 4 {
                let extra = (large_new as u64 >> 10).saturating_mul(per_mb) / 1024;
                ns = ns.max(h.cfg.slice_ns.saturating_add(extra).min(assist_cap_ns()));
                // gcx4: multi-MB allocations since the last slice get the
                // young-slice assist rate and cap too (a cycle chased by
                // 4-8 MB buffers never ended at 450 us per buffer:
                // array_sparse, 41 slices, nothing freed)
                let ypm = young_assist_ns_per_mb();
                if ypm != 0 && large_new >= young_assist_min() {
                    let extra = (large_new as u64 >> 10).saturating_mul(ypm) / 1024;
                    ns = ns.max(h.cfg.slice_ns.saturating_add(extra).min(young_assist_cap_ns()));
                }
            }
            if TRACE_NS.load(Ordering::Relaxed) != 0 && run > quarter.saturating_mul(8) {
                eprintln!("JDGC trace   runaway slice during_kb={} quarter_kb={} large_kb={}", during >> 10, quarter >> 10, h.large_bytes >> 10);
            }
            slice(h, Budget::new(ns, usize::MAX));
            // A block's free bytes are charged once, when acquired. A
            // refill in that same block does not advance young_alloc.
            h.next_slice = if short_refills(h) {
                h.young_alloc
            } else {
                h.young_alloc.saturating_add(h.cfg.slice_bytes >> (during / quarter).min(6))
            };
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

/// Inspect allocation boundaries after closing all open TLAB regions.
/// An incremental marker can temporarily have marks in only one of the
/// two representations, so compare them only between collections.
pub(crate) unsafe fn verify_metadata(h: &mut Heap) -> Result<(), &'static str> {
    let pz = pause_begin(h, P_WALK);
    finish_sweep(h);
    let result = check_metadata(h);
    pause_end(h, pz);
    result
}

/// Close open allocation regions while their owners are stopped. Reading
/// 11 bytes of metadata per block avoids a scan of every object, especially
/// on large heaps. Include unswept allocations just like GC.stat.
pub(crate) unsafe fn stats_by_size(h: &mut Heap) -> [SizeStats; SIZE_CLASSES] {
    let pz = pause_begin(h, P_WALK);
    let mut out: [SizeStats; SIZE_CLASSES] = std::array::from_fn(|i| SizeStats {
        freed: h.freed_by_size[i],
        ..SizeStats::default()
    });
    for &b in &h.blocks {
        let seen = *sizes_seen(b);
        let counts = *size_counts(b);
        for i in 0..SIZE_CLASSES {
            out[i].live += u64::from(counts[i]);
            out[i].blocks += u64::from(counts[i] != 0);
            out[i].total_blocks += u64::from(seen & (1 << i) != 0);
        }
    }
    out[SIZE_CLASSES - 1].live += INDEX.read().unwrap_or_else(|e| e.into_inner()).large.len() as u64;
    pause_end(h, pz);
    out
}

unsafe fn check_metadata(h: &Heap) -> Result<(), &'static str> {
    let idx = INDEX.read().unwrap_or_else(|e| e.into_inner());
    let idle = matches!(h.cycle, Cycle::Idle);
    let mut blocks = HashSet::with_capacity(h.blocks.len());
    for &b in &h.blocks {
        if block_of(b) != b || idx.chunk_of(b).is_none() || !blocks.insert(b) {
            return Err("JDGC: invalid or duplicate heap block");
        }
        let mut next = DATA_START / GRANULE;
        let mut counts = [0u16; SIZE_CLASSES];
        for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
            let mut starts = *((b + OFF_START_BM + wi * 8) as *const u64);
            let marks = *((b + OFF_MARK_BM + wi * 8) as *const u64);
            if idle && marks & !starts != 0 {
                return Err("JDGC: mark without an allocated object");
            }
            while starts != 0 {
                let g = wi * 64 + starts.trailing_zeros() as usize;
                starts &= starts - 1;
                let end = find_end(b, g);
                if g < next || end <= g || !bm_get(b, OFF_END_BM, end) {
                    return Err("JDGC: invalid or overlapping object extent");
                }
                next = end + 1;
                counts[size_class(end + 1 - g)] += 1;
                if idle {
                    let p = (b + g * GRANULE) as *const Header;
                    if ((*p).flags & GC_MARK != 0) != bm_get(b, OFF_MARK_BM, g) {
                        return Err("JDGC: inconsistent mark and header");
                    }
                }
            }
        }
        if counts != *size_counts(b) || counts.iter().enumerate().any(|(i, &n)| n != 0 && *sizes_seen(b) & (1 << i) == 0) {
            return Err("JDGC: inconsistent size class counts");
        }
    }
    let mut bytes = 0usize;
    let mut end = 0;
    for (&ptr, &size) in &idx.large {
        if ptr < end || size < core::mem::size_of::<Header>() || ptr % GRANULE != 0 {
            return Err("JDGC: invalid large object extent");
        }
        end = ptr.checked_add(size).ok_or("JDGC: large object extent overflow")?;
        bytes = bytes.checked_add(size).ok_or("JDGC: large object size overflow")?;
    }
    if bytes != h.large_bytes {
        return Err("JDGC: inconsistent large object accounting");
    }
    Ok(())
}

/// Occupancy at the time of the diagnostic snapshot. Line marks describe
/// the *last sweep*, while start bits also include unswept allocations.
/// Close open regions and count the union of actual object spans instead.
#[derive(Default)]
pub(crate) struct Occupancy {
    pub free: usize,
    pub partial: usize,
    pub full: usize,
    pub lines: usize,
    pub bytes: usize,
}

pub(crate) unsafe fn occupancy(h: &mut Heap) -> Occupancy {
    let pz = pause_begin(h, P_WALK);
    let mut out = Occupancy::default();
    for &b in &h.blocks {
        let mut lines = 0;
        let mut next_line = META_LINES;
        for wi in (DATA_START / GRANULE / 64)..(BLOCK_SIZE / GRANULE / 64) {
            let mut starts = *((b + OFF_START_BM + wi * 8) as *const u64);
            while starts != 0 {
                let g = wi * 64 + starts.trailing_zeros() as usize;
                starts &= starts - 1;
                let end = find_end(b, g);
                out.bytes += (end + 1 - g) * GRANULE;
                let first = (g * GRANULE / LINE_SIZE).max(next_line);
                next_line = end * GRANULE / LINE_SIZE + 1;
                lines += next_line - first;
            }
        }
        out.lines += lines;
        match lines {
            0 => out.free += 1,
            USABLE_LINES => out.full += 1,
            _ => out.partial += 1,
        }
    }
    pause_end(h, pz);
    out
}

/// Stop-the-world walk over every allocated object. Specialize the callback
/// so a histogram can read the header and update a counter in the same loop.
/// The world is stopped first, then the pending sweep is finished, so `f`
/// sees exactly the objects that are not known dead; open TLAB regions are
/// closed by `pause_begin`. Forwarded old copies are skipped.
pub unsafe fn walk_heap(h: &mut Heap, mut f: impl FnMut(*mut Header)) {
    let pz = pause_begin(h, P_WALK);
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

/// Tests: one slice of the running full cycle bounded by `work` units (not
/// time: deterministic on a loaded machine). True when the cycle is idle.
#[cfg(test)]
pub unsafe fn step_cycle(h: &mut Heap, work: usize) -> bool {
    if matches!(h.cycle, Cycle::Idle) || matches!(h.cycle, Cycle::Young(_)) {
        return matches!(h.cycle, Cycle::Idle);
    }
    h.in_gc = true;
    let _guard = InGc(h as *mut Heap);
    let pz = pause_begin(h, P_SLICE);
    let mut kind = P_SLICE;
    cycle_step(h, &pz.tg, &mut Budget::new(u64::MAX / 4, work), &mut kind);
    let mut pz = pz;
    pz.kind = kind;
    pause_end(h, pz);
    matches!(h.cycle, Cycle::Idle)
}

/// Run a whole collection now, synchronously (GC.start, out of blocks).
/// `full`: complete (or run) a full cycle; otherwise a young collection
/// (or the completion of a running cycle). The sweep is finished too, so
/// finalizers of the dead have run when this returns.
pub unsafe fn collect_locked(h: &mut Heap, want_full: bool) {
    start_locked(h, want_full, true, true);
}

/// Join only work already in progress. Called with the heap lock before
/// changing collection policy. A paused marker can otherwise outlive GC.disable.
pub unsafe fn finish_active(h: &mut Heap) {
    if h.in_gc {
        return;
    }
    h.in_gc = true;
    let _guard = InGc(h as *mut Heap);
    while !matches!(h.cycle, Cycle::Idle) {
        slice(h, Budget::unlimited());
    }
    finish_sweep(h);
}

pub unsafe fn start_locked(h: &mut Heap, want_full: bool, immediate_mark: bool, immediate_sweep: bool) {
    if h.in_gc {
        return;
    }
    h.in_gc = true;
    let _guard = InGc(h as *mut Heap);
    finish_young(h);
    finish_sweep(h);
    let full = want_full || (h.need_full && h.allow_full_mark) || !matches!(h.cycle, Cycle::Idle);
    h.profile.begin(Instant::now(), h.stats.moved_objects, full);
    h.profile.manual(want_full, immediate_sweep);
    if full {
        let mut pz = pause_begin(h, P_SYNC);
        let immediate = immediate_mark || h.disabled || h.cfg.stress;
        if matches!(h.cycle, Cycle::Idle) {
            cycle_begin(h);
            h.evac_stw = immediate;
        }
        let mut k = P_SYNC;
        if immediate {
            while !cycle_step(h, &pz.tg, &mut Budget::unlimited(), &mut k) {}
        } else {
            cycle_step(h, &pz.tg, &mut Budget::new(h.cfg.slice_ns, usize::MAX), &mut k);
            h.next_slice = h.young_alloc.saturating_add(h.cfg.slice_bytes);
        }
        pz.kind = P_SYNC;
        pause_end(h, pz);
    } else {
        collect_young(h);
        // A requested minor collection always finishes marking.
        finish_young(h);
    }
    if immediate_sweep || h.disabled {
        finish_sweep(h);
    }
}
