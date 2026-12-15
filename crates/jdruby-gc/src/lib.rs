//! JDGC (Julia's Dream GC): the JDRuby allocator and collector.
//!
//! * Immix-style mark-region heap: 32 KiB blocks of 128-byte lines
//!   (`block`), thread-local bump allocation into runs of free lines
//!   (`alloc` fast path: TLS load, bump, limit check, start bit, header
//!   store; end bits are derived lazily by `heap::close_tlab`), an overflow block for medium objects and a separate large
//!   object space (>= 8 KiB).
//! * Roots: native stacks and saved registers of every registered thread are
//!   scanned conservatively (objects found there are pinned); root providers
//!   and per-Kind trace callbacks are precise.
//! * Sticky-mark-bit generations with an object remembered set fed by
//!   `write_barrier`: stop-the-world young collections, and incremental
//!   full cycles (clearing, marking in time-bounded slices, termination)
//!   whose incremental-update barrier is the same `write_barrier` (see
//!   collect.rs for the barrier choice and phases).
//! * Lazy sweeping: pauses only list blocks to sweep; the allocator sweeps.
//! * Stop-the-world through `ThreadHead::interrupt` (`INTERRUPT_GC`) and
//!   `safepoint`; blocking regions with `blocking_enter`/`blocking_leave`.
//! * Off-heap memory accounting (`adjust_external`), per-Kind finalizers, a
//!   Ruby-level finalizer hook (`FL_FINALIZE`), weak slots and weak callbacks.
//! * Pause log (`pause_log`) and phase timers (`Stats::phase_ns`), and a
//!   marking verifier (`Config::verify`).
//!
//! * Card marking for large objects (`write_barrier_slot`, 512-byte cards).
//!
//! * Evacuation of unpinned objects of sparse blocks in the terminating
//!   pause of a full cycle (collect.rs "Evacuation"; opt-in,
//!   `JDRUBY_GC_EVAC_KB`). Trace hooks visit precise references by slot.
//!
//! Not built yet: parallel marking inside pauses, young collections during
//! a full cycle.
//!
//! Rules for callbacks: trace callbacks and root providers run with the
//! world stopped (any pause, including incremental slices) and only call
//! `Visitor` methods. Finalizers run during the lazy sweep, on an allocating
//! thread holding the heap lock with other threads running: they may free
//! memory and call `adjust_external` / `unregister_weak_slot` /
//! `stack_range_remove`, but must not allocate, collect, touch other heap
//! objects, or call `is_heap_object`.

mod block;
mod collect;
mod heap;
mod mem;
mod thread;
#[cfg(test)]
mod tests;

pub use mem::mem_report;
pub use collect::{Visitor, PAUSE_NAMES, PHASE_NAMES, PH_LAZY_SWEEP};
pub use heap::LARGE_MIN;
pub use thread::INTERRUPT_GC;

use jdruby_abi::{Header, ThreadHead, Value};
pub(crate) use jdruby_abi::GC_BITS_MASK;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// GC header bits (inside `Header::flags` bits 8..16).
pub const GC_MARK: u64 = 1 << 8;
pub const GC_REM: u64 = 1 << 9;
pub const GC_PINNED: u64 = 1 << 10;
pub const GC_LARGE: u64 = 1 << 11;
/// Survived one young collection without being promoted (see collect.rs
/// "Aging"); the next young collection that reaches it promotes it.
pub const GC_AGED: u64 = 1 << 12;
/// Transient, only during a young collection: aged in this one (its mark is
/// dropped again after the sweep).
pub(crate) const GC_AGING: u64 = 1 << 13;
/// Never moved by evacuation, permanently: the object's address escaped
/// (C extension / native code, address-keyed table, identity hash or
/// `object_id` taken). Set with `pin_permanent`; survives collections.
pub const GC_NOMOVE: u64 = 1 << 15;
#[derive(Clone, Debug)]
pub struct Config {
    /// Heap size before the first full collection; young collections run
    /// after about half of this has been allocated.
    pub initial_heap: usize,
    /// Hard limit for heap bytes (blocks + large objects); exceeded => abort.
    pub max_heap: usize,
    /// Bytes allocated between young collections (0 = half of `initial_heap`).
    pub young_size: usize,
    /// Heap goal after a full collection: live + external bytes times
    /// `growth`% (at least `initial_heap`). `growth` starts here and is
    /// adapted within `[min_growth_pct, max_growth_pct]` so that full-cycle
    /// pauses take about `gc_cpu_pct`% of the time (collect.rs "Pacing").
    /// `JDRUBY_GC_OLD_GROWTH=<pct>` fixes it.
    pub old_growth_pct: usize,
    pub min_growth_pct: usize,
    pub max_growth_pct: usize,
    pub gc_cpu_pct: usize,
    /// Collect on every allocation slow path (and shrink holes) for testing.
    pub stress: bool,
    /// After every marking (young and full), re-mark from the roots into a
    /// side set and abort if a reachable object is unmarked (missed barrier).
    pub verify: bool,
    /// Time budget of one incremental full-cycle slice (ns).
    pub slice_ns: u64,
    /// Young-pause target (ns) that sizes the young space
    /// (`adapt_young_limit`); 0 = `slice_ns`. `JDRUBY_GC_YOUNG_US`.
    pub young_pause_ns: u64,
    /// Bytes allocated between two slices of a full cycle.
    pub slice_bytes: usize,
    /// Evacuation: live bytes of sparse blocks copied out per incremental
    /// full cycle (in its terminating pause; 0 = off). `JDRUBY_GC_EVAC_KB`.
    pub evac_bytes: usize,
    /// ... per stop-the-world full collection (`GC.start`, out of memory).
    pub evac_sync_bytes: usize,
    /// Blocks whose live bytes (at their last sweep) are below this percent
    /// of the block's data area are evacuation candidates.
    pub evac_pct: usize,
}
impl Config {
    pub const DEFAULT: Config = Config {
        initial_heap: 8 << 20,
        max_heap: usize::MAX,
        young_size: 0,
        // adaptive (see the field docs and bench/gc/README.md Round 6)
        old_growth_pct: 200,
        min_growth_pct: 150,
        max_growth_pct: 400,
        gc_cpu_pct: 25,
        stress: false,
        verify: false,
        slice_ns: 300_000,
        young_pause_ns: 0,
        slice_bytes: 256 << 10,
        // off by default: opt in with JDRUBY_GC_EVAC_KB (open crash with
        // candidate selection, see bench/gc/README.md "Evacuation")
        evac_bytes: 0,
        evac_sync_bytes: 0,
        evac_pct: 50,
    };
}
impl Default for Config {
    fn default() -> Self {
        Config::DEFAULT
    }
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Objects/bytes allocated (TLAB counters are flushed at each collection).
    pub allocated_objects: u64,
    pub allocated_bytes: u64,
    pub young_collections: u64,
    /// Pauses of incremental young collections that ended without
    /// finishing marking (collect.rs `collect_young`).
    pub young_slices: u64,
    pub full_collections: u64,
    pub total_pause_ns: u64,
    pub max_pause_ns: u64,
    pub last_pause_ns: u64,
    /// Part of the pauses spent waiting for threads to reach a safepoint.
    pub total_stop_ns: u64,
    pub freed_objects: u64,
    pub finalized_objects: u64,
    pub last_marked: u64,
    /// Bytes in marked lines plus live large objects after the last collection.
    pub live_bytes: u64,
    pub heap_bytes: u64,
    pub large_bytes: u64,
    pub external_bytes: i64,
    pub blocks: u64,
    /// Blocks whose pages were returned to the OS (cumulative).
    pub released_blocks: u64,
    /// Pacer growth (% of live) chosen after the last full cycle.
    pub growth_pct: u64,
    /// Highest heap size (blocks + large objects) so far.
    pub peak_heap_bytes: u64,
    /// Cumulative ns per phase (`PHASE_NAMES`); all inside pauses except
    /// `lazy_sweep`, which runs on allocation slow paths.
    pub phase_ns: [u64; collect::NPHASES],
    /// Verifier runs (`Config::verify`).
    pub verified: u64,
    /// Evacuation (cumulative): objects/bytes copied out of candidate
    /// blocks, candidate blocks chosen, live candidate objects that stayed
    /// (pinned, unmovable kind, or over budget), slots updated.
    pub moved_objects: u64,
    pub moved_bytes: u64,
    pub evac_blocks: u64,
    pub evac_stayed: u64,
    pub evac_slots: u64,
}
impl Stats {
    pub(crate) const ZERO: Stats = Stats {
        allocated_objects: 0,
        allocated_bytes: 0,
        young_collections: 0,
        young_slices: 0,
        full_collections: 0,
        total_pause_ns: 0,
        max_pause_ns: 0,
        last_pause_ns: 0,
        total_stop_ns: 0,
        freed_objects: 0,
        finalized_objects: 0,
        last_marked: 0,
        live_bytes: 0,
        heap_bytes: 0,
        large_bytes: 0,
        external_bytes: 0,
        blocks: 0,
        released_blocks: 0,
        growth_pct: 0,
        peak_heap_bytes: 0,
        phase_ns: [0; collect::NPHASES],
        verified: 0,
        moved_objects: 0,
        moved_bytes: 0,
        evac_blocks: 0,
        evac_stayed: 0,
        evac_slots: 0,
    };
}

pub type TraceFn = unsafe fn(obj: *mut Header, v: &mut Visitor);
pub type FinalizeFn = unsafe fn(obj: *mut Header);
pub type RootFn = unsafe fn(&mut Visitor);
pub type WeakFn = unsafe fn(&WeakCtx);
pub type CanMoveFn = unsafe fn(obj: *mut Header) -> bool;
pub type MoveFn = unsafe fn(old: *mut Header, new: *mut Header);

pub(crate) static TRACE: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
pub(crate) static FINALIZE: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
pub(crate) static CAN_MOVE: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
pub(crate) static MOVED: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
pub(crate) static FIN_HOOK: AtomicUsize = AtomicUsize::new(0);
pub(crate) static ROOTS: Mutex<Vec<RootFn>> = Mutex::new(Vec::new());
pub(crate) static WEAK_SLOTS: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
pub(crate) static STACK_RANGES: Mutex<std::collections::BTreeMap<usize, (usize, usize, usize)>> = Mutex::new(std::collections::BTreeMap::new());
pub(crate) static WEAK_CBS: Mutex<Vec<WeakFn>> = Mutex::new(Vec::new());

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

const _: () = assert!(jdruby_abi::GC_BLOCK_SIZE == block::BLOCK_SIZE && jdruby_abi::GC_OFF_START_BM == block::OFF_START_BM);
const _: () = assert!(jdruby_abi::GC_INLINE_MAX == heap::LARGE_MIN && block::GRANULE == 8);
const _: () = assert!(
    std::mem::offset_of!(thread::Tlab, cursor) == jdruby_abi::TLAB_CURSOR_OFFSET
        && std::mem::offset_of!(thread::Tlab, limit) == jdruby_abi::TLAB_LIMIT_OFFSET
        && std::mem::offset_of!(thread::Tlab, count) == jdruby_abi::TLAB_COUNT_OFFSET
);

/// The calling thread's TLAB words for inline allocation in compiled code
/// (see jdruby-abi `THREAD_TLAB_OFFSET`); null if the thread is not
/// registered. Valid until the thread unregisters.
pub fn tlab_words() -> *mut u64 {
    let rec = thread::current();
    if rec.is_null() { core::ptr::null_mut() } else { unsafe { &mut (*rec).tlab as *mut thread::Tlab as *mut u64 } }
}

/// Configure the collector. May be called again (e.g. by tests) to change
/// pacing; the heap itself persists.
pub fn init(cfg: Config) {
    let mut h = heap::lock_heap(thread::current());
    // start small; adapt_young_limit grows it while pauses stay short
    h.young_limit = heap::young_limit_for(&cfg).min(1 << 20).max(if cfg.stress { 0 } else { 256 << 10 });
    h.full_threshold = h.full_threshold.max(cfg.initial_heap);
    h.growth_pct = cfg.old_growth_pct.max(110);
    if h.pacer_last.is_none() {
        h.full_trigger = h.full_threshold;
    }
    h.cfg = cfg;
    // adaptive tenuring restarts from aging (a new configuration)
    h.tenure_all = false;
    if let Some(p) = std::env::var("JDRUBY_GC_CPU_PCT").ok().and_then(|s| s.parse::<usize>().ok()) {
        h.cfg.gc_cpu_pct = p;
    }
    if std::env::var_os("JDRUBY_GC_OLD_GROWTH").is_some() {
        // explicit growth: no adaptation
        h.cfg.min_growth_pct = h.growth_pct;
        h.cfg.max_growth_pct = h.growth_pct;
    }
    // background sweepers: JDRUBY_GC_THREADS=n (default 1 with >= 2 CPUs)
    let n = std::env::var("JDRUBY_GC_THREADS").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or_else(|| {
        if std::thread::available_parallelism().map_or(1, |n| n.get()) >= 2 { 1 } else { 0 }
    });
    drop(h);
    collect::start_sweepers(n.min(8));
    let mut h = heap::lock_heap(thread::current());
    // unit tests always verify; elsewhere opt in (JDRUBY_GC_VERIFY=1)
    h.cfg.verify |= cfg!(test) || std::env::var_os("JDRUBY_GC_VERIFY").is_some();
    if let Some(us) = std::env::var("JDRUBY_GC_SLICE_US").ok().and_then(|s| s.parse::<u64>().ok()) {
        h.cfg.slice_ns = us * 1000;
    }
    if let Some(us) = std::env::var("JDRUBY_GC_YOUNG_US").ok().and_then(|s| s.parse::<u64>().ok()) {
        h.cfg.young_pause_ns = us * 1000;
    }
    if let Some(us) = std::env::var("JDRUBY_GC_TRACE_US").ok().and_then(|s| s.parse::<u64>().ok()) {
        collect::TRACE_NS.store(us * 1000, Ordering::Relaxed);
    }
    if let Some(n) = std::env::var("JDRUBY_GC_AGING_CAP").ok().and_then(|s| s.parse::<usize>().ok()) {
        collect::AGING_CAP_N.store(n, Ordering::Relaxed);
    }
    if let Some(kb) = std::env::var("JDRUBY_GC_YOUNG_KB").ok().and_then(|s| s.parse::<usize>().ok()) {
        h.cfg.young_size = kb << 10;
        h.young_limit = heap::young_limit_for(&h.cfg);
    }
    if let Some(us) = std::env::var("JDRUBY_GC_PAUSE_LIMIT_US").ok().and_then(|s| s.parse::<u64>().ok()) {
        collect::PAUSE_LIMIT_NS.store(us * 1000, Ordering::Relaxed);
    }
    if let Some(kb) = std::env::var("JDRUBY_GC_EVAC_KB").ok().and_then(|s| s.parse::<usize>().ok()) {
        h.cfg.evac_bytes = kb << 10;
        h.cfg.evac_sync_bytes = if kb == 0 { 0 } else { (64usize << 20).max(kb << 10) };
    }
    if let Some(p) = std::env::var("JDRUBY_GC_EVAC_PCT").ok().and_then(|s| s.parse::<usize>().ok()) {
        h.cfg.evac_pct = p;
    }
    if let Some(kb) = std::env::var("JDRUBY_GC_SLICE_KB").ok().and_then(|s| s.parse::<usize>().ok()) {
        h.cfg.slice_bytes = kb << 10;
    }
    // JDRUBY_GC_CHECK=1: every precise reference must be an object start
    // (always on in debug builds); a dangling one aborts with its holder
    collect::CHECK.store(std::env::var_os("JDRUBY_GC_CHECK").is_some(), Ordering::Relaxed);
}

/// Allocate `size` bytes (header included, multiple of 8, >= 16). The header
/// is set (`flags` without GC bits, `class`) and the body zeroed. May collect.
/// The calling thread must be registered.
#[inline(always)]
pub unsafe fn alloc(size: usize, flags: u64, class: Value) -> *mut Header {
    let rec = thread::current();
    if !rec.is_null() && size & 7 == 0 && size >= 16 && size < LARGE_MIN {
        let t = &mut (*rec).tlab;
        let p = t.cursor;
        let end = p + size;
        if end <= t.limit {
            t.cursor = end;
            t.count += 1;
            return heap::init_obj(p, size, flags, class);
        }
    }
    heap::alloc_slow(size, flags, class)
}

/// Evacuation hooks of a kind. A kind is moved only if it has a `can`
/// hook and it returns true for the object (sub-kinds, payload checks);
/// `moved(old, new)` runs right after the bytes were copied (rebase
/// pointers into the object itself, e.g. inline element storage). Objects
/// with `GC_PINNED`/`GC_NOMOVE`/`FL_FINALIZE`/`FL_EXIVAR` never move.
pub fn set_move_hooks(kind: u8, can: Option<CanMoveFn>, moved: Option<MoveFn>) {
    CAN_MOVE[kind as usize].store(can.map_or(0, |f| f as usize), Ordering::Release);
    MOVED[kind as usize].store(moved.map_or(0, |f| f as usize), Ordering::Release);
}

/// Pin `v` permanently (`GC_NOMOVE`): call when its address escapes to
/// code that JDGC cannot update (C extensions, native buffers, tables keyed
/// by address, identity hashes). Immediates are ignored.
#[inline]
pub fn pin_permanent(v: Value) {
    if v.is_heap() {
        unsafe { (*v.as_ptr()).flags |= GC_NOMOVE };
    }
}

/// Diagnostics (`JDRUBY_GC_CHECK`, verifier reports): name of the class
/// whose object address is given (called only for valid object starts).
pub fn set_describe_hook(f: fn(u64) -> String) {
    collect::DESCRIBE.store(f as usize, Ordering::Release);
}

pub fn set_kind_hooks(kind: u8, trace: Option<TraceFn>, finalize: Option<FinalizeFn>) {
    TRACE[kind as usize].store(trace.map_or(0, |f| f as usize), Ordering::Release);
    FINALIZE[kind as usize].store(finalize.map_or(0, |f| f as usize), Ordering::Release);
}

/// Called (before the kind finalizer) for every dead object with
/// `FL_FINALIZE` set. Runs during the sweep: record the address and run
/// Ruby-level finalizer procs later, outside the collector.
pub fn set_finalizer_hook(f: Option<FinalizeFn>) {
    FIN_HOOK.store(f.map_or(0, |f| f as usize), Ordering::Release);
}

/// Set `FL_FINALIZE` on a heap object (Ruby-level finalizer). Use this
/// instead of setting the flag directly: the sweep skips the headers of dead
/// objects in blocks not flagged as holding finalizable objects.
pub unsafe fn set_finalizable(obj: *mut Header) {
    (*obj).flags |= jdruby_abi::FL_FINALIZE;
    if (*obj).flags & GC_LARGE == 0 {
        *block::fin_flag(block::block_of(obj as usize)) = 1;
    }
}

/// Extra conservative root range: a suspended coroutine stack `[lo, hi)`.
/// With a non-null `owner` the range is scanned only if the owner object is
/// reachable by other means (so an abandoned suspended fiber, whose stack
/// refers to its own Fiber object, can still be collected; its finalizer
/// must call `stack_range_remove`). `key` identifies the range.
pub unsafe fn stack_range_set(key: usize, owner: *mut Header, lo: usize, hi: usize) {
    lock(&STACK_RANGES).insert(key, (owner as usize, lo & !7, hi & !7));
}
pub fn stack_range_remove(key: usize) {
    lock(&STACK_RANGES).remove(&key);
}
/// Highest scanned address of the calling thread's active stack.
pub fn stack_base() -> usize {
    let rec = thread::current();
    if rec.is_null() { 0 } else { unsafe { (*rec).stack_base } }
}
/// Switch the calling thread's active stack (coroutine switch): the
/// conservative scan of this thread now covers `[sp, base)`.
pub unsafe fn set_stack_base(base: usize) {
    let rec = thread::current();
    if !rec.is_null() {
        (*rec).stack_base = base;
    }
}

pub fn add_root_provider(f: unsafe fn(&mut Visitor)) {
    lock(&ROOTS).push(f);
}

/// Register the calling thread. `stack_base` is the highest address of its
/// stack that may hold Values (stacks grow down); everything from the current
/// stack pointer up to it is scanned conservatively.
pub unsafe fn register_thread(th: *mut ThreadHead, stack_base: *const u8) {
    thread::register(th, stack_base as usize);
}

/// Unregister the calling thread (must be the thread that registered `th`).
pub unsafe fn unregister_thread(_th: *mut ThreadHead) {
    thread::unregister(|rec| {
        let mut g = lock(&heap::GLOBAL_REMSET);
        g.extend((*rec).remset.drain(..).map(|p| p as usize));
        heap::close_tlab(&mut (*rec).tlab);
        heap::FLUSHED_OBJECTS.fetch_add((*rec).tlab.count, Ordering::Relaxed);
    });
}

/// Call after storing `new` into a field (or off-heap buffer) of `obj`.
///
/// `new` counts as young unless it has `GC_MARK` without `GC_AGING`: while
/// an incremental young collection runs, the survivors it is aging carry
/// `GC_MARK` (they look black to the marker) but become young again when it
/// ends, so an old holder that receives one between two pauses must be
/// remembered too (test `aging_value_stored_into_old_holder`). Outside a
/// young collection no object has `GC_AGING`, so this is the plain "new is
/// unmarked" test.
#[inline(always)]
pub unsafe fn write_barrier(obj: *mut Header, new: Value) {
    if new.is_heap() && (*obj).flags & (GC_MARK | GC_REM) == GC_MARK && (*new.as_ptr()).flags & (GC_MARK | GC_AGING) != GC_MARK {
        remember_slow(obj);
    }
}

/// Unconditionally remember `obj` if it is old (bulk stores, memcpy into an
/// array buffer, C extensions writing without barriers).
pub unsafe fn remember(obj: *mut Header) {
    if (*obj).flags & (GC_MARK | GC_REM) == GC_MARK {
        remember_slow(obj);
    }
}

#[cold]
#[inline(never)]
unsafe fn remember_slow(obj: *mut Header) {
    if collect::TRACE_NS.load(Ordering::Relaxed) != 0 && (*obj).kind_bits() == 7 {
        trace_whole_remember(obj);
    }
    let a = core::sync::atomic::AtomicU64::from_ptr(&mut (*obj).flags);
    if a.fetch_or(GC_REM, Ordering::AcqRel) & GC_REM != 0 {
        return;
    }
    let rec = thread::current();
    if rec.is_null() {
        lock(&heap::GLOBAL_REMSET).push(obj as usize);
    } else {
        (*rec).remset.push(obj);
    }
}

#[cold]
unsafe fn trace_whole_remember(obj: *mut Header) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let data = *((obj as *const u8).add(24) as *const usize);
    let big = data >= 24 && heap::INDEX.read().map(|i| i.large.contains_key(&(data - 24))).unwrap_or(false);
    if big && N.fetch_add(1, Ordering::Relaxed) < 4 {
        eprintln!("JDGC trace whole-Array remember {:p}:
{}", obj, std::backtrace::Backtrace::force_capture());
    }
}

/// Slot-aware barrier: call after storing `new` into the Value slot `slot`
/// that lies inside heap object `obj`. For a large object only the card
/// (512 bytes) holding the slot is dirtied and only dirty cards are scanned
/// by the next young pause / marking slice; for a small object this is
/// `write_barrier(obj, new)` (so `obj` must be the object whose trace hook
/// covers the slot).
#[inline(always)]
pub unsafe fn write_barrier_slot(obj: *mut Header, slot: *const Value, new: Value) {
    // aging values count as young (see `write_barrier`)
    if new.is_heap() && (*obj).flags & GC_MARK != 0 && (*new.as_ptr()).flags & (GC_MARK | GC_AGING) != GC_MARK {
        card_slow(obj, slot as usize, 1);
    }
}

/// Bulk form of `write_barrier_slot`: `n` slots starting at `from` inside
/// `obj` were written without individual barriers.
#[inline(always)]
pub unsafe fn remember_slots(obj: *mut Header, from: *const Value, n: usize) {
    if n != 0 && (*obj).flags & GC_MARK != 0 {
        card_slow(obj, from as usize, n);
    }
}

/// Large object is in a remembered set for its dirty cards (remset entries
/// for card scanning carry tag bit 0 = 1).
pub const GC_CREM: u64 = 1 << 14;

#[cold]
#[inline(never)]
unsafe fn card_slow(obj: *mut Header, a: usize, n: usize) {
    if (*obj).flags & GC_LARGE == 0 {
        if (*obj).flags & GC_REM == 0 {
            remember_slow(obj);
        }
        return;
    }
    let o = obj as usize;
    let cards = heap::cards_of(o);
    let c0 = (a - o) >> heap::CARD_SHIFT;
    let c1 = (a + n * 8 - 1 - o) >> heap::CARD_SHIFT;
    for c in c0..=c1 {
        *cards.add(c) = 1;
    }
    let f = core::sync::atomic::AtomicU64::from_ptr(&mut (*obj).flags);
    if f.load(Ordering::Relaxed) & GC_CREM != 0 || f.fetch_or(GC_CREM, Ordering::AcqRel) & GC_CREM != 0 {
        return;
    }
    let e = (o | 1) as *mut Header;
    let rec = thread::current();
    if rec.is_null() {
        lock(&heap::GLOBAL_REMSET).push(e as usize);
    } else {
        (*rec).remset.push(e);
    }
}

/// A container that is old (or black during marking) just moved its
/// `n` Value elements into the fresh large buffer `new` (data at +24, same
/// offset as in `old`, the previous buffer, or null if the elements were
/// inline/in a small buffer). Instead of remembering the owner (which would
/// retrace the whole buffer through it in the next pause), the buffer is
/// born old and only the cards that may hold young (or, during marking,
/// unscanned) references are dirtied: outside a cycle the card bytes of an
/// old large `old` are copied (same slot offsets => same card indices),
/// otherwise all cards of the copied range. Returns false (caller falls
/// back to `write_barrier(owner, new)` + `remember_slots`) when the owner is
/// young or a cycle is clearing marks.
pub unsafe fn adopt_buffer(owner: *mut Header, new: *mut Header, old: *mut Header, n: usize) -> bool {
    if (*owner).flags & GC_MARK == 0 || (*new).flags & GC_LARGE == 0 {
        return false;
    }
    let h = heap::lock_heap(thread::current());
    // Card bytes of the old buffer stay exact while a young collection runs:
    // 0 = no young reference stored since its last scan, 1 = dirty (still
    // to scan), the collection's tag = scanned in it with aging references
    // (marked; skipped again in it, dirty for the next one). Copied, they
    // mean the same for the new buffer (same slot offsets). Only a full
    // cycle needs every card dirty: parts of the old buffer the marker has
    // not reached yet may hold white references that cards do not record.
    // (All-dirty during young collections made hash_ops scan a fresh 25 MB
    // table in one runaway pause, 2.2 ms.)
    let marking = match h.cycle {
        collect::Cycle::Idle | collect::Cycle::Young(_) => false,
        collect::Cycle::Marking { .. } => true,
        collect::Cycle::Clearing { .. } => return false,
    };
    // lock_heap may have waited for a collection: re-check
    if (*owner).flags & GC_MARK == 0 {
        return false;
    }
    (*new).flags |= GC_MARK;
    if n == 0 {
        return true;
    }
    let nb = new as usize;
    let cards = heap::cards_of(nb);
    let nc = (24 + n * 8 + (1 << heap::CARD_SHIFT) - 1) >> heap::CARD_SHIFT;
    let mut any = false;
    // (an aging old buffer was young before this collection: no cards kept)
    if !marking && !old.is_null() && (*old).flags & (GC_LARGE | GC_MARK | GC_AGING) == (GC_LARGE | GC_MARK) {
        let oc = heap::cards_of(old as usize);
        for c in 0..nc {
            let d = *oc.add(c);
            *cards.add(c) = d;
            any |= d != 0;
        }
    } else {
        core::ptr::write_bytes(cards, 1, nc);
        any = true;
    }
    drop(h);
    if any {
        let f = core::sync::atomic::AtomicU64::from_ptr(&mut (*new).flags);
        if f.fetch_or(GC_CREM, Ordering::AcqRel) & GC_CREM == 0 {
            let rec = thread::current();
            if rec.is_null() {
                lock(&heap::GLOBAL_REMSET).push(nb | 1);
            } else {
                (*rec).remset.push((nb | 1) as *mut Header);
            }
        }
    }
    true
}

/// The single owner of buffer `old` (an Array/String/Hash storage object it
/// alone references) has just replaced it by a new one. An old large buffer
/// would otherwise stay until the next full cycle (a Hash grown to 2M
/// entries leaves as many bytes of old buffers behind); it is freed at the
/// next young collection instead, unless a conservative root (a Rust slice
/// still borrowed from it, a fiber stack) pins it then. Anything else
/// (small, young, or during a full cycle) is left to the collector.
pub unsafe fn retire_buffer(old: *mut Header) {
    // an aging buffer (marked by the running young collection, young again
    // after it) is in its aging list: left to the collector
    if old.is_null() || (*old).flags & (GC_LARGE | GC_MARK | GC_AGING) != (GC_LARGE | GC_MARK) {
        return;
    }
    let mut h = heap::lock_heap(thread::current());
    // Also while an incremental young collection runs (most of the time in
    // programs that grow big tables): the owner no longer refers to `old`,
    // so nothing can reach it again; card entries of it still pending are
    // drained before `young_finish`, and deferred ones set `GC_CREM` before
    // it, which keeps it for the next young collection.
    if (*old).flags & (GC_MARK | GC_AGING) != GC_MARK {
        return;
    }
    match h.cycle {
        collect::Cycle::Idle | collect::Cycle::Young(_) => h.retired.push(old as usize),
        // marked by the running cycle: unmarked by its termination
        collect::Cycle::Marking { .. } => h.retired_cycle.push(old as usize),
        // marks are being cleared: the cycle frees it if it stays unreachable
        collect::Cycle::Clearing { .. } => {}
    }
}

/// Every stop-the-world pause so far: (kind index into `PAUSE_NAMES`, ns).
pub fn pause_log() -> Vec<(u8, u64)> {
    heap::lock_heap(thread::current()).pauses.clone()
}

/// Run a collection now, synchronously, including the sweep (`full`: also
/// collect old objects; a running incremental cycle is completed).
pub fn collect(full: bool) {
    let rec = thread::current();
    let mut h = heap::lock_heap(rec);
    unsafe { collect::collect_locked(&mut h, full) };
}

/// Safepoint poll: the runtime calls this from `jd_rt_poll` when
/// `interrupt & INTERRUPT_GC` is set (it is cheap to call any time).
#[inline]
pub fn safepoint(_th: *mut ThreadHead) {
    if thread::REQUESTED.load(Ordering::Acquire) {
        let rec = thread::current();
        if !rec.is_null() {
            unsafe { thread::park(rec) };
        }
    }
}

/// Enter a region where this thread does not touch heap objects (blocking
/// syscall, long native computation). Collections proceed without it.
pub fn blocking_enter(_th: *mut ThreadHead) {
    let rec = thread::current();
    if !rec.is_null() {
        unsafe { thread::enter_blocking(rec) };
    }
}

/// Leave a blocking region; waits if a collection is running.
pub fn blocking_leave(_th: *mut ThreadHead) {
    let rec = thread::current();
    if !rec.is_null() {
        unsafe { thread::leave_blocking(rec) };
    }
}

/// Account malloc memory owned by heap objects (positive when allocated,
/// negative when freed). Drives collection pacing.
pub fn adjust_external(delta: isize) {
    heap::EXTERNAL.fetch_add(delta, Ordering::Relaxed);
}

pub fn stats() -> Stats {
    let rec = thread::current();
    let h = heap::lock_heap(rec);
    let mut s = h.stats.clone();
    s.heap_bytes = h.heap_bytes() as u64;
    s.large_bytes = h.large_bytes as u64;
    s.blocks = h.blocks.len() as u64;
    s.external_bytes = heap::EXTERNAL.load(Ordering::Relaxed) as i64;
    s.allocated_objects += heap::FLUSHED_OBJECTS.load(Ordering::Relaxed);
    if !rec.is_null() {
        unsafe { s.allocated_objects += (*rec).tlab.count };
    }
    s
}

/// Heap occupancy for `JDRUBY_GC_STATS` (finishes the pending sweep first):
/// blocks by state, bytes in used lines vs bytes of live objects (start bits
/// of swept blocks), and large-object bytes including the card prefixes.
pub fn census() -> String {
    let rec = thread::current();
    let mut h = heap::lock_heap(rec);
    unsafe { collect::finish_sweep(&mut h) };
    let (mut free, mut part, mut full, mut used_lines, mut obj_bytes) = (0usize, 0usize, 0usize, 0usize, 0usize);
    for &b in h.blocks.iter() {
        let lm = unsafe { block::line_marks(b) };
        let fl = (block::META_LINES..block::LINES).filter(|&l| unsafe { *lm.add(l) } == 0).count();
        if fl == block::USABLE_LINES {
            free += 1;
        } else if fl == 0 {
            full += 1;
        } else {
            part += 1;
        }
        used_lines += block::USABLE_LINES - fl;
        unsafe {
            for wi in (block::DATA_START / block::GRANULE / 64)..(block::BLOCK_SIZE / block::GRANULE / 64) {
                let mut w = *((b + block::OFF_START_BM + wi * 8) as *const u64);
                while w != 0 {
                    let g = wi * 64 + w.trailing_zeros() as usize;
                    w &= w - 1;
                    obj_bytes += (block::find_end(b, g) + 1 - g) * block::GRANULE;
                }
            }
        }
    }
    let idx = heap::INDEX.read().unwrap_or_else(|e| e.into_inner());
    let prefix: usize = idx.large.values().map(|&s| heap::card_prefix(s)).sum();
    let mb = |x: usize| x as f64 / 1048576.0;
    // pause histogram in thread CPU time (wall minus OS descheduling)
    let mut cpu = h.pauses_cpu.clone();
    let mut cpu_line = String::new();
    if !cpu.is_empty() && cpu.iter().any(|&c| c != 0) {
        let desched = h.pauses.iter().zip(cpu.iter()).filter(|(w, &c)| w.1 > c + 500_000).count();
        cpu.sort_unstable();
        let q = |p: f64| cpu[((cpu.len() as f64 * p) as usize).min(cpu.len() - 1)] as f64 / 1e6;
        cpu_line = format!(
            "JDGC pauses cpu    n={:<6} p50={:.3}ms p99={:.3}ms p999={:.3}ms max={:.3}ms descheduled>0.5ms={}
",
            cpu.len(),
            q(0.5),
            q(0.99),
            q(0.999),
            *cpu.last().unwrap() as f64 / 1e6,
            desched
        );
    }
    {
        // promoted garbage: per full cycle, old-space bytes at its start minus
        // its live size; "waiting": old space now minus the last live size
        let pg: Vec<String> = h.promoted_garbage.iter().map(|&b| format!("{:.1}", mb(b))).collect();
        let old_now = h.used_lines.max(0) as usize * block::LINE_SIZE + h.large_bytes;
        cpu_line.push_str(&format!(
            "JDGC old promoted_garbage_mb=[{}] old_now_mb={:.1} last_live_mb={:.1} old_growth_since_mb={:.1}\n",
            pg.join(","),
            mb(old_now),
            h.stats.live_bytes as f64 / 1048576.0,
            mb(old_now.saturating_sub(h.stats.live_bytes as usize))
        ));
    }
    let lim = collect::PAUSE_LIMIT_NS.load(Ordering::Relaxed);
    if lim != 0 {
        cpu_line.push_str(&format!(
            "JDGC pause_limit us={} over={} over_descheduled={}\n",
            lim / 1000,
            collect::PAUSE_OVER.load(Ordering::Relaxed),
            collect::PAUSE_OVER_DESCHED.load(Ordering::Relaxed)
        ));
    }
    format!(
        "{cpu_line}JDGC census blocks free={free} partial={part} full={full} used_lines_mb={:.1} object_mb={:.1} line_frag={:.1}% large_mb={:.1} card_prefix_mb={:.2}\nJDGC evac candidates={} moved={} moved_mb={:.1} stayed={} slots={} evac_ms={:.2}",
        mb(used_lines * block::LINE_SIZE),
        mb(obj_bytes),
        if used_lines > 0 { 100.0 * (1.0 - obj_bytes as f64 / (used_lines * block::LINE_SIZE) as f64) } else { 0.0 },
        mb(h.large_bytes),
        mb(prefix),
        h.stats.evac_blocks,
        h.stats.moved_objects,
        mb(h.stats.moved_bytes as usize),
        h.stats.evac_stayed,
        h.stats.evac_slots,
        h.stats.phase_ns[collect::PH_EVAC] as f64 / 1e6
    )
}

/// Call `f` for every allocated object (finishes the pending sweep first,
/// so dead objects are not visited; objects allocated since the last
/// collection are). `f` must not allocate. Other threads must not allocate
/// meanwhile (the heap lock is held, so their slow paths wait).
pub unsafe fn for_each_object(mut f: impl FnMut(*mut Header)) {
    let rec = thread::current();
    let mut h = heap::lock_heap(rec);
    collect::finish_sweep(&mut h);
    // start bits are set at allocation (also inside open TLAB regions)
    for &b in h.blocks.iter() {
        for wi in (block::DATA_START / block::GRANULE / 64)..(block::BLOCK_SIZE / block::GRANULE / 64) {
            let mut w = *((b + block::OFF_START_BM + wi * 8) as *const u64);
            while w != 0 {
                let g = wi * 64 + w.trailing_zeros() as usize;
                w &= w - 1;
                f((b + g * block::GRANULE) as *mut Header);
            }
        }
    }
    let idx = heap::INDEX.read().unwrap_or_else(|e| e.into_inner());
    for &p in idx.large.keys() {
        f(p as *mut Header);
    }
}

/// Heap walk for `ObjectSpace.each_object`: stops the world (a pause of
/// kind `sync`), finishes the pending lazy sweep (so no dead, unswept object
/// is returned), and collects every allocated object for which `keep`
/// returns true. Safe during an incremental full cycle: the result is
/// returned to the caller, who must root it before allocating (runtime
/// vm.rs `heap_objects` does); roots are rescanned by the cycle's
/// termination, so returned objects that were white get marked there.
/// Objects not yet found unreachable are included (as in CRuby). `keep` must
/// not allocate or take the heap lock.
pub fn heap_objects(keep: &mut dyn FnMut(*mut Header) -> bool) -> Vec<Value> {
    let rec = thread::current();
    let mut h = heap::lock_heap(rec);
    let mut out = Vec::new();
    unsafe { collect::walk_heap(&mut h, &mut |p| if keep(p) { out.push(Value(p as u64)) }) };
    out
}

/// True iff `word` is the exact start address of a live-or-unswept JDGC object.
pub fn is_heap_object(word: u64) -> bool {
    if word & 7 != 0 || word == 0 {
        return false;
    }
    let idx = heap::INDEX.read().unwrap_or_else(|e| e.into_inner());
    unsafe { idx.find(word as usize, false).is_some() }
}

/// Register a weak slot: after each collection, if `*slot` refers to an
/// object that died, it is set to `nil`. Unregister before the slot's memory
/// goes away.
pub unsafe fn register_weak_slot(slot: *mut Value) {
    lock(&WEAK_SLOTS).insert(slot as usize);
}
pub unsafe fn unregister_weak_slot(slot: *mut Value) {
    lock(&WEAK_SLOTS).remove(&(slot as usize));
}

/// Callback run after marking, before finalizers (WeakMap, symbol table):
/// drop entries for which `ctx.is_alive(v)` is false.
pub fn add_weak_callback(f: WeakFn) {
    lock(&WEAK_CBS).push(f);
}

pub struct WeakCtx {
    pub(crate) _p: (),
}
impl WeakCtx {
    /// Valid only inside a weak callback.
    pub fn is_alive(&self, v: Value) -> bool {
        !v.is_heap() || unsafe { (*v.as_ptr()).flags & GC_MARK != 0 || collect::is_fwd(v.as_ptr()) }
    }
    /// The current address of `v` (objects may have been evacuated by this
    /// collection): tables holding `v` must store this instead.
    pub fn forwarded(&self, v: Value) -> Value {
        if v.is_heap() && unsafe { collect::is_fwd(v.as_ptr()) } { unsafe { (*v.as_ptr()).class } } else { v }
    }
}
