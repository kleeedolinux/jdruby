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

pub mod allocstats;
mod block;
mod collect;
mod conc;
mod heap;
mod mem;
pub mod profile;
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
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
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
/// Header bits 24..25: GC-owned age (main 25104; jdruby-abi object.rs):
/// young survivals beyond the first, for `Config::young_age` > 1. Written
/// only in young pauses; mutator flag updates (`fl_set`, bytes 2..3) keep
/// them.
pub const GC_AGE_SHIFT: u32 = 24;
pub const GC_AGE_MASK: u64 = 3 << GC_AGE_SHIFT;
/// Never moved by evacuation, permanently: the object's address escaped
/// (C extension / native code, address-keyed table, identity hash or
/// `object_id` taken). Set with `pin_permanent`; survives collections.
pub const GC_NOMOVE: u64 = 1 << 15;
/// Frame-allocated object (non-escaping block's Proc/Env, decision 24958):
/// its memory lives in a native frame or fiber stack, not in the heap. The
/// GC never marks, sweeps, moves or remembers it (it must never carry
/// `GC_MARK`, which makes every write barrier with it as owner a no-op);
/// a precise reference to it traces its fields as roots; a heap object
/// referring to it is an escape bug (aborts under `JDRUBY_GC_VERIFY` /
/// `JDRUBY_GC_CHECK`). Conservative words pointing at it are ignored
/// (not in a heap page), so a stack object must live in scanned stack
/// memory or be referenced precisely (frame chain, root provider).
/// Bit 23 of the common `FL_*` range (20..22 are runtime flags).
pub const FL_STACK: u64 = 1 << 23;

/// Initialise the header of a frame-allocated object at `p`: `flags` =
/// kind and `FL_*` bits (GC bits are cleared), `class` as for a heap object.
#[inline(always)]
pub unsafe fn init_stack_obj(p: *mut Header, flags: u64, class: Value) {
    (*p).flags = (flags & !GC_BITS_MASK) | FL_STACK;
    (*p).class = class;
}

// Header updates by mutator code (rt23; ADR 0004 "header writes"). A
// concurrent marker sets `GC_MARK` with an atomic OR on byte 1 of the header
// (the GC bits 8..16); a plain read-modify-write of the whole word by a
// mutator (`hdr(v).flags |= FL_FROZEN`) can write back a stale byte 1 and
// drop that mark. These helpers write only bytes 2..4 (`FL_*`, bits 16..32)
// or bytes 4..8 (kind-specific bits 32..64), so they never race with the
// GC byte; they cost the same as the plain update. Use them for every
// header flag change of a heap object (`JDRUBY_GC_VERIFY` checks, in
// concurrent cycles, that no mark was dropped).
const _: () = assert!(cfg!(target_endian = "little"));

/// Set `FL_*` bits (`bits` within 16..32) of heap object `v`.
#[inline(always)]
pub fn fl_set(v: Value, bits: u64) {
    debug_assert!(bits & !0xffff_0000 == 0);
    unsafe {
        let q = (v.as_ptr() as *mut u8).add(2) as *mut u16;
        core::ptr::write_volatile(q, core::ptr::read_volatile(q) | (bits >> 16) as u16);
    }
}
/// Clear `FL_*` bits (`bits` within 16..32) of heap object `v`.
#[inline(always)]
pub fn fl_clear(v: Value, bits: u64) {
    debug_assert!(bits & !0xffff_0000 == 0);
    unsafe {
        let q = (v.as_ptr() as *mut u8).add(2) as *mut u16;
        core::ptr::write_volatile(q, core::ptr::read_volatile(q) & !((bits >> 16) as u16));
    }
}
/// Replace the kind-specific bits 32..64 of heap object `v` by `b`.
#[inline(always)]
pub fn set_kind_bits(v: Value, b: u64) {
    unsafe { core::ptr::write_volatile((v.as_ptr() as *mut u32).add(1), b as u32) };
}

/// True iff `v` refers to a frame-allocated object.
#[inline(always)]
pub fn is_stack_obj(v: Value) -> bool {
    v.is_heap() && unsafe { (*v.as_ptr()).flags & FL_STACK != 0 }
}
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
    /// Bytes allocated between two slices. Zero schedules work on the
    /// next allocation slow path, leaving bump allocation unchanged.
    pub slice_bytes: usize,
    /// Evacuation: live bytes of sparse blocks copied out per incremental
    /// full cycle (in its terminating pause; 0 = off). `JDRUBY_GC_EVAC_KB`.
    pub evac_bytes: usize,
    /// ... per stop-the-world full collection (`GC.start`, out of memory).
    pub evac_sync_bytes: usize,
    /// Blocks whose live bytes (at their last sweep) are below this percent
    /// of the block's data area are evacuation candidates.
    pub evac_pct: usize,
    /// Young collections an object survives before it is promoted, minus
    /// one: 1 = the second one that reaches it promotes it (`GC_AGED`);
    /// 2..=4 count further survivals in the age bits (`GC_AGE_MASK`, rt23).
    /// `JDRUBY_GC_AGE` (vm.rs).
    pub young_age: u32,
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
        slice_ns: 40_000,
        young_pause_ns: 0,
        slice_bytes: 0,
        // off by default: opt in with JDRUBY_GC_EVAC_KB (open crash with
        // candidate selection, see bench/gc/README.md "Evacuation")
        evac_bytes: 0,
        evac_sync_bytes: 0,
        evac_pct: 50,
        // 1 here (the crate's unit tests are written for promotion at the
        // second survival); the RUNTIME default is 2 (jdruby-runtime vm.rs,
        // gcx3; `JDRUBY_GC_AGE=1` = old behaviour). rt18 saw dangling Hash
        // keys with 2 on a much older tree (cause not found then); re-gated
        // on gcx3's b8: rails-new x100 with JDRUBY_HASH_CHECK +
        // JDRUBY_GC_CHECK_LARGE 0 bad, mailer x3000 0 bad, stress+verify
        // conform green. Rails lane: GC time -10..27%, peak RSS -10 MB,
        // binary_trees peak 97 -> 89 MB (bench/gc/README.md round 13).
        young_age: 1,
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
    /// Total pauses, including those outside the retained history.
    pub pause_count: u64,
    pub total_pause_ns: u64,
    /// Ruby's opt-in timing counters, independent of pause diagnostics.
    pub measured_mark_ns: u64,
    pub measured_sweep_ns: u64,
    pub max_pause_ns: u64,
    /// Longest individual sweep batch outside a pause on an allocating thread.
    pub max_lazy_sweep_ns: u64,
    /// Refills that drained an unfinished sweep at four nursery budgets.
    pub forced_sweeps: u64,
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
    pub external_growth: u64,
    pub old_external_growth: u64,
    pub old_objects: u64,
    pub empty_blocks: u64,
    pub compact_count: u64,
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
    /// Large objects grown in place (`grow_large`, cumulative).
    pub grown_in_place: u64,
}
impl Stats {
    pub(crate) const ZERO: Stats = Stats {
        allocated_objects: 0,
        allocated_bytes: 0,
        young_collections: 0,
        young_slices: 0,
        full_collections: 0,
        pause_count: 0,
        total_pause_ns: 0,
        measured_mark_ns: 0,
        measured_sweep_ns: 0,
        max_pause_ns: 0,
        max_lazy_sweep_ns: 0,
        forced_sweeps: 0,
        last_pause_ns: 0,
        total_stop_ns: 0,
        freed_objects: 0,
        finalized_objects: 0,
        last_marked: 0,
        live_bytes: 0,
        heap_bytes: 0,
        large_bytes: 0,
        external_bytes: 0,
        external_growth: 0,
        old_external_growth: 0,
        old_objects: 0,
        empty_blocks: 0,
        compact_count: 0,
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
        grown_in_place: 0,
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
/// key -> (owner, lo, hi, registration number).
pub(crate) static STACK_RANGES: Mutex<std::collections::BTreeMap<usize, (usize, usize, usize, u64)>> = Mutex::new(std::collections::BTreeMap::new());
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

// Invalid and overflowing overrides leave the configured value alone. A
// wrapped zero can otherwise disable a threshold or force GC on every refill.
fn micros(s: &str) -> Option<u64> {
    s.parse::<u64>().ok()?.checked_mul(1000)
}
fn kib(s: &str) -> Option<usize> {
    s.parse::<usize>().ok()?.checked_mul(1024)
}
fn env_ns(key: &str) -> Option<u64> {
    micros(&std::env::var(key).ok()?)
}
fn env_kib(key: &str) -> Option<usize> {
    kib(&std::env::var(key).ok()?)
}

/// Configure the collector. May be called again (e.g. by tests) to change
/// pacing; the heap itself persists.
pub fn init(cfg: Config) {
    let mut h = heap::lock_heap(thread::current());
    h.profile.init();
    h.pauses.set_limit(if std::env::var_os("JDRUBY_GC_STATS").is_some() { 131_072 } else { 4096 });
    heap::LOCAL_HOLES.store(!cfg.stress && std::env::var("JDRUBY_GC_LOCAL_HOLES").map_or(false, |v| v == "1"), Ordering::Relaxed);
    // start small; adapt_young_limit grows it while pauses stay short
    h.young_limit = heap::young_limit_for(&cfg).min(1 << 20).max(if cfg.stress { 0 } else { 256 << 10 });
    h.full_threshold = h.full_threshold.max(cfg.initial_heap);
    h.growth_pct = cfg.old_growth_pct.max(110);
    if h.pacer_last.is_none() {
        h.full_trigger = h.full_threshold;
    }
    collect::YOUNG_AGE.store(cfg.young_age.clamp(1, 4), Ordering::Relaxed);
    h.startup_stress = cfg.stress;
    h.cfg = cfg;
    // adaptive tenuring restarts from aging (a new configuration)
    h.tenure_all = false;
    h.high_survival = false;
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
    #[cfg(unix)]
    collect::register_fork_handlers();
    collect::watch_init();
    collect::start_sweepers(n.min(8));
    let mut h = heap::lock_heap(thread::current());
    // unit tests always verify; elsewhere opt in (JDRUBY_GC_VERIFY=1)
    h.cfg.verify |= cfg!(test) || std::env::var_os("JDRUBY_GC_VERIFY").is_some();
    if let Some(ns) = env_ns("JDRUBY_GC_SLICE_US") {
        h.cfg.slice_ns = ns;
    }
    if let Some(ns) = env_ns("JDRUBY_GC_YOUNG_US") {
        h.cfg.young_pause_ns = ns;
    }
    if let Some(ns) = env_ns("JDRUBY_GC_TRACE_US") {
        collect::TRACE_NS.store(ns, Ordering::Relaxed);
    }
    if let Some(n) = std::env::var("JDRUBY_GC_AGING_CAP").ok().and_then(|s| s.parse::<usize>().ok()) {
        collect::AGING_CAP_N.store(n, Ordering::Relaxed);
        collect::AGING_CAP_FIXED.store(true, Ordering::Relaxed);
    }
    if let Some(bytes) = env_kib("JDRUBY_GC_YOUNG_KB") {
        h.cfg.young_size = bytes;
        h.young_limit = heap::young_limit_for(&h.cfg);
    }
    // JDRUBY_GC_PAUSE_LOG_US: alias of the pause limit log (phase + root
    // provider breakdown of every pause over the threshold)
    if let Some(ns) = env_ns("JDRUBY_GC_PAUSE_LIMIT_US").or_else(|| env_ns("JDRUBY_GC_PAUSE_LOG_US")) {
        collect::PAUSE_LIMIT_NS.store(ns, Ordering::Relaxed);
    }
    if let Some(bytes) = env_kib("JDRUBY_GC_EVAC_KB") {
        h.cfg.evac_bytes = bytes;
        h.cfg.evac_sync_bytes = if bytes == 0 { 0 } else { (64usize << 20).max(bytes) };
    }
    if let Some(p) = std::env::var("JDRUBY_GC_EVAC_PCT").ok().and_then(|s| s.parse::<usize>().ok()) {
        h.cfg.evac_pct = p;
    }
    if let Some(bytes) = env_kib("JDRUBY_GC_SLICE_KB") {
        h.cfg.slice_bytes = bytes;
    }
    // JDRUBY_GC_CHECK=1: every precise reference must be an object start
    // (always on in debug builds); a dangling one aborts with its holder
    collect::CHECK.store(std::env::var_os("JDRUBY_GC_CHECK").is_some(), Ordering::Relaxed);
    allocstats::ON.store(std::env::var_os("JDRUBY_ALLOC_STATS").is_some(), Ordering::Relaxed);
    if allocstats::ON.load(Ordering::Relaxed) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| unsafe {
            atexit(alloc_stats_at_exit);
        });
    }
}

extern "C" {
    fn atexit(f: extern "C" fn()) -> i32;
}
/// The alloc stats report was produced (runtime `shutdown`).
static ALLOC_REPORTED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// Exit paths that skip the runtime's `shutdown` (`exit` from native code,
/// `Kernel#exit` in a forked child, `abort`-free process::exit): report at
/// libc exit. (`_exit`/`exit!` and fatal signals still print nothing.)
extern "C" fn alloc_stats_at_exit() {
    if !ALLOC_REPORTED.load(Ordering::Relaxed) {
        let top = std::env::var("JDRUBY_ALLOC_STATS_TOP").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
        eprint!("{}", allocstats::report(0, top));
    }
}

/// Allocate `size` bytes (header included, multiple of 8, >= 16). The header
/// is set (`flags` without GC bits, `class`) and the body zeroed. May collect.
/// The calling thread must be registered.
#[inline(always)]
pub unsafe fn alloc(size: usize, flags: u64, class: Value) -> *mut Header {
    if allocstats::ON.load(Ordering::Relaxed) {
        return alloc_recorded(size, flags, class);
    }
    let rec = thread::current();
    if !rec.is_null() && size & 7 == 0 && size >= 16 && size < LARGE_MIN {
        let t = &mut (*rec).tlab;
        let p = t.cursor;
        let end = p + size;
        if end <= t.limit {
            t.cursor = end;
            t.note_alloc();
            return heap::init_obj(p, size, flags, class);
        }
    }
    heap::alloc_slow(size, flags, class)
}

/// Objects grown in place by `try_extend` (stats).
pub static EXTENDED: AtomicU64 = AtomicU64::new(0);

/// **In-place growth of the newest object** (gcx2): if `obj` (a block
/// object of `old_size` bytes, as passed to `alloc`) is the last object
/// bump-allocated by the calling thread in its current hole (or overflow
/// block) and the hole has room, it now has `new_size` bytes (multiple of 8,
/// `< LARGE_MIN`) and true is returned: nothing is copied, the added bytes
/// read as zero (holes are zeroed when handed out). Otherwise nothing
/// changes and the caller reallocates as before. A buffer that an append
/// loop keeps growing is usually still the newest allocation, so growth
/// costs no copy and leaves no dead buffer behind. Large objects grow with
/// `grow_large`. Never collects.
#[inline]
pub unsafe fn try_extend(obj: *mut Header, old_size: usize, new_size: usize) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let rec = thread::current();
    let p = obj as usize;
    if rec.is_null() || (old_size | new_size) & 7 != 0 || new_size <= old_size || new_size >= LARGE_MIN || old_size < 16 {
        return false;
    }
    if !*ON.get_or_init(|| std::env::var("JDRUBY_GC_EXTEND").map_or(true, |v| v != "0")) {
        return false;
    }
    let t = &mut (*rec).tlab;
    let old_end = p + old_size;
    let new_end = p + new_size;
    let recorded = if old_end == t.cursor && new_end <= t.limit {
        t.cursor = new_end;
        t.recorded
    } else if old_end == t.ov_cursor && new_end <= t.ov_limit {
        t.ov_cursor = new_end;
        t.ov_recorded
    } else {
        return false;
    };
    if p < recorded {
        // its end bit was already recorded (a pause closed the region): move
        // it; later closes derive nothing for the extension (no start there)
        let b = block::block_of(p);
        block::bm_clear(b, block::OFF_END_BM, block::granule(old_end - 8));
        block::bm_set(b, block::OFF_END_BM, block::granule(new_end - 8));
        let counts = &mut *block::size_counts(b);
        counts[block::size_class(old_size / block::GRANULE)] -= 1;
        counts[block::size_class(new_size / block::GRANULE)] += 1;
        *block::sizes_seen(b) |= 1 << block::size_class(new_size / block::GRANULE);
    }
    EXTENDED.fetch_add(1, Ordering::Relaxed);
    true
}

/// `alloc` with `JDRUBY_ALLOC_STATS` on (allocstats.rs).
#[cold]
#[inline(never)]
unsafe fn alloc_recorded(size: usize, flags: u64, class: Value) -> *mut Header {
    let rec = thread::current();
    let p = 'a: {
        if !rec.is_null() && size & 7 == 0 && size >= 16 && size < LARGE_MIN {
            let t = &mut (*rec).tlab;
            let p = t.cursor;
            let end = p + size;
            if end <= t.limit {
                t.cursor = end;
                t.note_alloc();
                break 'a heap::init_obj(p, size, flags, class);
            }
        }
        heap::alloc_slow(size, flags, class)
    };
    allocstats::record(p, (size.max(16) + 7) & !7);
    p
}

/// `JDRUBY_ALLOC_STATS` report (allocstats.rs), top `top` sites.
pub fn alloc_stats_report(top: usize) -> String {
    ALLOC_REPORTED.store(true, Ordering::Relaxed);
    allocstats::report(stats().allocated_objects, top)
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
        // atomic: a concurrent marker may be setting GC_MARK (conc.rs)
        unsafe { core::sync::atomic::AtomicU64::from_ptr(&mut (*v.as_ptr()).flags).fetch_or(GC_NOMOVE, Ordering::AcqRel) };
    }
}

/// Diagnostics (`JDRUBY_GC_CHECK`, verifier reports): name of the class
/// whose object address is given (called only for valid object starts).
pub fn set_describe_hook(f: fn(u64) -> String) {
    collect::DESCRIBE.store(f as usize, Ordering::Release);
}

/// Diagnostics (verifier reports): a short description of the object at the
/// given address (class, String bytes, Hash size; no Ruby calls).
pub fn set_describe_obj_hook(f: fn(u64) -> String) {
    collect::DESCRIBE_OBJ.store(f as usize, Ordering::Release);
}
/// Diagnostics (crash1): follow the large object at `a` from now on; only
/// while `JDRUBY_GC_WATCH` is set (otherwise a no-op: no watch output in
/// normal runs).
pub fn watch_set(a: usize) {
    if collect::WATCH.load(Ordering::Relaxed) != 0 {
        collect::wlog(format!("JDGC watch now {a:#x}"));
        collect::WATCH.store(a, Ordering::Relaxed);
    }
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
    core::sync::atomic::AtomicU64::from_ptr(&mut (*obj).flags).fetch_or(jdruby_abi::FL_FINALIZE, Ordering::AcqRel);
    if (*obj).flags & GC_LARGE == 0 {
        *block::fin_flag(block::block_of(obj as usize)) = 1;
        block::fin_line_set(block::block_of(obj as usize), obj as usize);
    }
}

/// Extra conservative root range: a suspended coroutine stack `[lo, hi)`.
/// With a non-null `owner` the range is scanned only if the owner object is
/// reachable by other means (so an abandoned suspended fiber, whose stack
/// refers to its own Fiber object, can still be collected; its finalizer
/// must call `stack_range_remove`). `key` identifies the range.
pub unsafe fn stack_range_set(key: usize, owner: *mut Header, lo: usize, hi: usize) {
    let seq = RANGE_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    lock(&STACK_RANGES).insert(key, (owner as usize, lo & !7, hi & !7, seq));
}
pub fn stack_range_remove(key: usize) {
    lock(&STACK_RANGES).remove(&key);
}
/// Registration number for prescan scheduling. An unchanged number does
/// not imply unchanged words: another context may write captured slots.
static RANGE_SEQ: AtomicU64 = AtomicU64::new(0);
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

/// Generational append-only root list for global tables whose entries are
/// never removed (interned frozen strings, regexp literals, ...): a young
/// collection visits only the entries after the old prefix (entries that
/// survived into the old generation are skipped from then on: old objects
/// are freed only by full cycles, which visit everything); full cycles and
/// the verifier visit all. `JDRUBY_GC_GENROOTS=0` visits everything always.
pub struct GenRoots {
    v: Vec<Value>,
    old: usize,
    /// full cycles: entries `..scan` visited by cycle `epoch`
    scan: usize,
    epoch: u64,
}
impl GenRoots {
    pub const fn new() -> GenRoots {
        GenRoots { v: Vec::new(), old: 0, scan: 0, epoch: 0 }
    }
    #[inline]
    pub fn push(&mut self, x: Value) {
        self.v.push(x);
    }
    pub fn len(&self) -> usize {
        self.v.len()
    }
    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }
    /// Entries skipped by young collections (diagnostics, tests).
    pub fn old_prefix(&self) -> usize {
        self.old
    }
    pub fn visit(&mut self, vis: &mut Visitor) {
        let ep = vis.epoch();
        if ep == 0 || !genroots_on() {
            // the verifier (or switched off): everything
            for &x in self.v.iter() {
                vis.visit_value(x);
            }
            return;
        }
        if !vis.is_young() {
            // full cycle: entries never change, so one visit per cycle is
            // enough; bounded by the pause's root quota, resumed by its
            // later pauses (the cycle does not end before all are visited)
            let s0 = if self.epoch == ep { self.scan.min(self.v.len()) } else { 0 };
            let n = vis.root_quota(self.v.len() - s0);
            for &x in self.v[s0..s0 + n].iter() {
                vis.visit_value(x);
            }
            self.epoch = ep;
            self.scan = s0 + n;
            return;
        }
        let mut k = self.old.min(self.v.len());
        while k < self.v.len() && vis.is_old(self.v[k]) {
            k += 1;
        }
        self.old = k;
        for &x in self.v[k..].iter() {
            vis.visit_value(x);
        }
    }
}
impl Default for GenRoots {
    fn default() -> Self {
        GenRoots::new()
    }
}
fn genroots_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::young_roots_switch("JDRUBY_GC_GENROOTS"))
}

/// rt20's young-pause mechanisms (`GenRoots` skip, old-block word skip,
/// suspended/blocked stack hit cache, per-collection unchanged-stack skip):
/// each has its own switch `<name>=0|1`; unset, all follow
/// `JDRUBY_GC_YOUNG_ROOTS` (default `YOUNG_ROOTS_DEFAULT`).
pub(crate) fn young_roots_switch(name: &str) -> bool {
    match std::env::var(name).as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => match std::env::var("JDRUBY_GC_YOUNG_ROOTS").as_deref() {
            Ok("0") => false,
            Ok("1") => true,
            _ => YOUNG_ROOTS_DEFAULT,
        },
    }
}
/// On since rt20's gate passed (2026-12-16); `JDRUBY_GC_YOUNG_ROOTS=0` is
/// the kill switch.
const YOUNG_ROOTS_DEFAULT: bool = true;

pub fn add_root_provider(f: unsafe fn(&mut Visitor)) {
    let mut g = lock(&ROOTS);
    let i = g.len();
    g.push(f);
    drop(g);
    if i < collect::NPROV && (std::env::var_os("JDRUBY_GC_PAUSE_LOG_US").is_some() || std::env::var_os("JDRUBY_GC_TRACE_US").is_some()) {
        // diagnostics: name the provider by its registering caller
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let name = bt
            .lines()
            .filter(|l| l.contains(": ") && !l.contains("backtrace") && !l.contains("add_root_provider"))
            .find(|l| !l.contains("jdruby_gc::"))
            .map(|l| l.split(": ").nth(1).unwrap_or("?").trim().to_string())
            .unwrap_or_else(|| format!("{:#x}", f as usize));
        *lock(&collect::PROV_NAMES[i]) = name;
    }
}

/// Stack-skip callback (yj6 25248): called (with the world stopped) before a
/// thread's native stack is scanned; it may push address ranges `[lo, hi)`
/// that hold provably dead words (stale interpreter/baseline registers).
/// Those ranges are not scanned. No callback registered = unchanged.
/// Kill switch: JDRUBY_GC_STACK_SKIP=0.
pub type StackSkipFn = fn(*const ThreadHead, &mut Vec<(usize, usize)>);
pub(crate) static STACK_SKIP_FN: AtomicUsize = AtomicUsize::new(0);

/// Register the stack-skip callback (see `StackSkipFn`).
pub fn set_stack_skip_fn(f: StackSkipFn) {
    STACK_SKIP_FN.store(f as usize, Ordering::Release);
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
        heap::FLUSHED_OBJECTS.fetch_add((*rec).tlab.count.load(Ordering::Relaxed), Ordering::Relaxed);
        collect::range_cache_forget_thread(rec as usize);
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
    let data = *((obj as *const u8).add(jdruby_abi::ARY_PTR_OFFSET) as *const usize);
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
    if collect::watched(o) {
        collect::wlog(format!("JDGC watch card_slow slot={:#x} n={n} cards {c0}..={c1} was={} flags={:#x}", a - o, *cards.add(c0), (*obj).flags & 0xffff));
    }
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

/// Kill switch of the crash1 adoption fix (`JDRUBY_GC_ADOPT_FIX=0`: copy the
/// cards of a buffer promoted by the running young collection, the old,
/// unsafe behaviour; A/B and the regression test only).
fn adopt_fix_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_ADOPT_FIX").as_deref() != Ok("0"))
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
    let mut h = heap::lock_heap(thread::current());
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
    // A fresh buffer that the running young collection found on the stack
    // (a termination attempt between `alloc` and here) is aging: its
    // collection's end would unmark it, leaving a young buffer that only
    // this old, unremembered owner refers to, freed by the next young
    // collection with all its entries (the rails-new dangling Hash key,
    // test `adopted_buffer_aging_at_adoption`). Dropping `GC_AGING` makes
    // it old for good (`young_finish` skips aging entries without it).
    let nf = core::sync::atomic::AtomicU64::from_ptr(&mut (*new).flags);
    nf.fetch_or(GC_MARK, Ordering::AcqRel);
    nf.fetch_and(!GC_AGING, Ordering::AcqRel);
    if n == 0 {
        return true;
    }
    let nb = new as usize;
    let cards = heap::cards_of(nb);
    let nc = (24 + n * 8 + (1 << heap::CARD_SHIFT) - 1) >> heap::CARD_SHIFT;
    let mut any = false;
    let mut tagged = false;
    // (an aging old buffer was young before this collection: no cards kept;
    // crash1: nor one the running young collection promoted (tenure, or a
    // second survival): it was young when the collection started, so stores
    // into it were never carded, and if a conservative root reached it first
    // its entries were never traced (buffers are traced by their owner,
    // whose later trace then skips the new, born-old buffer): copied clean
    // cards lost young keys of String's __fstrings Hash, rails dangling key)
    let fresh_old = !old.is_null() && collect::young_marked_now(&h, old as usize) && adopt_fix_on();
    if collect::watched(nb) || collect::watched(old as usize) {
        eprintln!("JDGC watch adopt: old marked by the running collection = {}", !old.is_null() && collect::young_marked_now(&h, old as usize));
    }
    if !marking && !old.is_null() && !fresh_old && (*old).flags & (GC_LARGE | GC_MARK | GC_AGING) == (GC_LARGE | GC_MARK) {
        let oc = heap::cards_of(old as usize);
        let tag = collect::young_card_tag(&h);
        for c in 0..nc {
            let d = *oc.add(c);
            *cards.add(c) = d;
            any |= d != 0;
            tagged |= tag.is_some() && Some(d) == tag;
        }
    } else {
        core::ptr::write_bytes(cards, 1, nc);
        any = true;
    }
    if collect::watched(nb) || collect::watched(old as usize) {
        eprintln!(
            "JDGC watch adopt new={nb:#x} old={:#x} old_flags={:#x} n={n} nc={nc} marking={marking} tag={:?} any={any} tagged={tagged}",
            old as usize,
            if old.is_null() { 0 } else { (*old).flags & 0xffff },
            collect::young_card_tag(&h)
        );
    }
    if tagged {
        // Cards carrying the running collection's tag were scanned in it
        // and hold aging references: its later pauses skip them, so the new
        // buffer must be in its deferred remembered list (as the old one
        // was) to have them rescanned by the next collection.
        collect::young_defer_card_rem(&mut h, nb);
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
    if !old.is_null() && collect::watched(old as usize) {
        collect::wlog(format!("JDGC watch retire flags={:#x}", (*old).flags & 0xffff));
    }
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

/// Grow the large buffer `obj` (its single owner is the caller) to
/// `new_bytes` without moving it: true if it was extended in place (the new
/// bytes read as zero; `obj` keeps its address, age and card state), false
/// if there is no reserved room (copy into a new buffer as before). Saves the
/// copy and the old + new double footprint of a regrow (hash_ops, Array
/// `<<`), as `realloc`/`mremap` do for CRuby. `JDRUBY_GC_GROW_IN_PLACE=0`
/// (or `JDRUBY_GC_LARGE_RESERVE=1`) turns it off.
pub unsafe fn grow_large(obj: *mut Header, new_bytes: usize) -> bool {
    if obj.is_null() || (*obj).flags & GC_LARGE == 0 {
        return false;
    }
    let Some(new_bytes) = heap::object_size(new_bytes) else { return false };
    let rec = thread::current();
    heap::drain_unmaps(rec);
    let mut h = heap::lock_heap(rec);
    let ok = heap::grow_large(&mut h, obj as usize, new_bytes);
    if ok && !rec.is_null() {
        // the growth is allocation: it drives collections like a slow-path
        // allocation (without this, a program that only grows buffers in
        // place never reached a young collection or a full-cycle slice)
        collect::on_slow_path(&mut h);
    }
    ok
}

/// Concurrent marking (`JDRUBY_GC_CONCURRENT=1`): may marker threads trace
/// objects of `kind` while mutators run? Only kinds whose trace hook reads
/// nothing but the object and its GC-heap buffers qualify (defaults: Object,
/// String, Array, Hash, Float, Bignum, Range, Proc, Env, Exception,
/// Internal); the others are traced in pauses.
pub fn set_kind_concurrent(kind: u8, ok: bool) {
    collect::set_kind_concurrent(kind, ok);
}

/// Concurrent marking counters: (marker ns, objects traced by markers,
/// fences, handovers, cycles finished with markers, objects deferred).
pub fn conc_stats() -> [u64; 6] {
    use conc::*;
    [&MARK_NS, &MARKED, &FENCES, &HANDOVERS, &CYCLES, &DEFERRED].map(|a| a.load(Ordering::Relaxed))
}

/// Most recent stop-the-world pauses (kind index into `PAUSE_NAMES`, ns),
/// oldest first. Keeps 4096 samples, or 131072 with JDRUBY_GC_STATS.
/// See `stats().pause_count` and `stats().total_pause_ns` for lifetime data.
pub fn pause_log() -> Vec<(u8, u64)> {
    heap::lock_heap(thread::current()).pauses.iter().map(|&(kind, wall, _)| (kind, wall)).collect()
}

/// Run a collection now, synchronously, including the sweep (`full`: also
/// collect old objects; a running incremental cycle is completed).
pub fn collect(full: bool) {
    let rec = thread::current();
    let mut h = heap::lock_heap(rec);
    unsafe { collect::collect_locked(&mut h, full) };
}

/// Ruby GC.start with the caller's scheduling preferences.
pub fn start(full: bool, immediate_mark: bool, immediate_sweep: bool) {
    let mut h = heap::lock_heap(thread::current());
    unsafe { collect::start_locked(&mut h, full, immediate_mark, immediate_sweep) };
}

/// Check allocation metadata in place without starting a collection.
pub fn verify_internal_consistency() -> Result<(), &'static str> {
    let mut h = heap::lock_heap(thread::current());
    unsafe { collect::verify_metadata(&mut h) }
}

/// Synchronous full collection with a second, independent trace from
/// roots before sweep. Use the ordinary verifier's fail-stop handling
/// for a missed edge and return allocation metadata errors to the caller.
/// The heap lock serializes this temporary policy with background work.
pub fn collect_verified() -> Result<(), &'static str> {
    let mut h = heap::lock_heap(thread::current());
    if h.in_gc {
        return Err("JDGC: already collecting");
    }
    let verify = h.cfg.verify;
    h.cfg.verify = true;
    unsafe { collect::collect_locked(&mut h, true) };
    h.cfg.verify = verify;
    unsafe { collect::verify_metadata(&mut h) }
}

/// Return the previous disabled state. Finish outstanding work before a
/// caller starts a region in which it expects GC.count to remain stable.
pub fn set_disabled(disabled: bool) -> bool {
    let mut h = heap::lock_heap(thread::current());
    if disabled && !h.disabled {
        unsafe { collect::finish_active(&mut h) };
    }
    core::mem::replace(&mut h.disabled, disabled)
}

pub fn allow_full_mark() -> bool {
    heap::lock_heap(thread::current()).allow_full_mark
}

/// A policy change must not split a cycle across two promotion rules.
pub fn set_allow_full_mark(allow: bool) {
    let mut h = heap::lock_heap(thread::current());
    if h.allow_full_mark != allow {
        unsafe { collect::finish_active(&mut h) };
        h.allow_full_mark = allow;
    }
}

/// The environment's verification/stress mode remains in force even if a
/// Ruby program temporarily switches its own GC.stress back off.
pub fn set_stress(stress: bool) {
    let mut h = heap::lock_heap(thread::current());
    let enabled = stress || h.startup_stress;
    if h.cfg.stress != enabled {
        unsafe { collect::finish_active(&mut h) };
        h.cfg.stress = enabled;
        heap::LOCAL_HOLES.store(!enabled && std::env::var("JDRUBY_GC_LOCAL_HOLES").as_deref() == Ok("1"), Ordering::Relaxed);
    }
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

/// GC.stat(:total_allocated_objects) without the heap lock. THREADS
/// protects both transfers of a mutator's count (retirement and exit).
/// Active mutators can keep allocating while we sample their counters.
pub fn total_allocated_objects() -> u64 {
    let g = lock(&thread::THREADS);
    let mut n = heap::STAT_ALLOC_OBJS.load(Ordering::Relaxed) + heap::FLUSHED_OBJECTS.load(Ordering::Relaxed);
    for &r in g.list.iter() {
        unsafe { n += (*r).tlab.count.load(Ordering::Relaxed) };
    }
    n
}

/// Diagnostic pause time, including ObjectSpace walks, regardless of
/// Ruby's GC.measure_total_time setting.
pub fn total_pause_ns() -> u64 {
    heap::STAT_PAUSE_NS.load(Ordering::Relaxed)
}

pub fn stats() -> Stats {
    let rec = thread::current();
    let h = heap::lock_heap(rec);
    let mut s = h.stats.clone();
    s.heap_bytes = h.heap_bytes() as u64;
    s.large_bytes = h.large_bytes as u64;
    s.blocks = h.blocks.len() as u64;
    s.external_bytes = heap::EXTERNAL.load(Ordering::Relaxed) as i64;
    s.external_growth = s.external_bytes.saturating_sub(h.ext_at_gc as i64).max(0) as u64;
    s.old_external_growth = s.external_bytes.saturating_sub(h.ext_at_full as i64).max(0) as u64;
    s.empty_blocks = h.free.len() as u64;
    s.allocated_objects = total_allocated_objects();
    s.old_objects = s.old_objects.min(s.allocated_objects.saturating_sub(s.freed_objects));
    if let Some(p) = memsnap_path() {
        // checked at most every 100 ms (Rails calls GC.stat per event)
        static LAST: AtomicU64 = AtomicU64::new(0);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        if t >= LAST.load(Ordering::Relaxed) + 100 {
            LAST.store(t, Ordering::Relaxed);
            if std::fs::remove_file(p).is_ok() {
                let line = memsnap_line(&*h);
                drop(h);
                eprintln!("{line}");
            }
        }
    }
    s
}

/// JDGC uses variable-sized allocations in shared blocks. A block can
/// contain several size classes. Large mappings contribute to occupancy
/// in the last class without claiming a block.
#[derive(Clone, Copy, Default, Debug)]
pub struct SizeStats {
    pub live: u64,
    pub freed: u64,
    pub blocks: u64,
    pub total_blocks: u64,
}

pub fn stats_by_size() -> [SizeStats; block::SIZE_CLASSES] {
    let mut h = heap::lock_heap(thread::current());
    unsafe { collect::stats_by_size(&mut h) }
}

/// rt25 memory attribution: `JDRUBY_GC_MEMSNAP=<file>`: a `stats()` call
/// (GC.stat) that finds `<file>` deletes it and prints one `JDGC memsnap`
/// line: block heap by state (free resident / free released / young / old
/// used lines), large bytes, live bytes, young limit, and the block address
/// ranges (`ranges=lo-hi,...`, hex) so a script can split /proc/PID/smaps
/// into GC heap vs other anonymous memory.
fn memsnap_path() -> Option<&'static str> {
    static P: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    P.get_or_init(|| std::env::var("JDRUBY_GC_MEMSNAP").ok().filter(|v| !v.is_empty() && v != "0")).as_deref()
}

fn memsnap_line(h: &heap::Heap) -> String {
    let (mut free_res, mut free_rel, mut young, mut old, mut old_free_lines, mut old_used_lines) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut bs: Vec<usize> = h.blocks.clone();
    for &b in bs.iter() {
        unsafe {
            if *block::list_state(b) == block::LS_FREE {
                if *block::released_flag(b) == 2 {
                    free_rel += 1;
                } else {
                    free_res += 1;
                }
                continue;
            }
            if *block::young(b) != 0 {
                young += 1;
                continue;
            }
            old += 1;
            let lm = block::line_marks(b);
            let fl = (block::META_LINES..block::LINES).filter(|&l| *lm.add(l) == 0).count();
            old_free_lines += fl;
            old_used_lines += block::USABLE_LINES - fl;
        }
    }
    bs.sort_unstable();
    let mut ranges = String::new();
    let mut i = 0;
    while i < bs.len() {
        let lo = bs[i];
        let mut hi = lo + block::BLOCK_SIZE;
        i += 1;
        while i < bs.len() && bs[i] == hi {
            hi += block::BLOCK_SIZE;
            i += 1;
        }
        if !ranges.is_empty() {
            ranges.push(',');
        }
        ranges.push_str(&format!("{lo:x}-{hi:x}"));
    }
    let mb = |x: usize| x as f64 / 1048576.0;
    let bm = |n: usize| mb(n * block::BLOCK_SIZE);
    format!(
        "JDGC memsnap blocks_mb={:.1} free_res_mb={:.1} free_rel_mb={:.1} young_mb={:.1} old_mb={:.1} old_used_lines_mb={:.1} old_free_lines_mb={:.1} large_mb={:.1} live_mb={:.1} young_limit_mb={:.1} full={} young={} released_total={} idle_released={} ranges={ranges}",
        bm(bs.len()),
        bm(free_res),
        bm(free_rel),
        bm(young),
        bm(old),
        mb(old_used_lines * block::LINE_SIZE),
        mb(old_free_lines * block::LINE_SIZE),
        mb(h.large_bytes),
        mb(h.stats.live_bytes as usize),
        mb(h.young_limit),
        h.stats.full_collections,
        h.stats.young_collections,
        h.stats.released_blocks,
        collect::IDLE_RELEASED.load(Ordering::Relaxed)
    )
}

/// Heap occupancy for `JDRUBY_GC_STATS` (finishes the pending sweep first):
/// blocks by state, bytes in occupied lines vs bytes of allocated objects
/// and large-object bytes including the card prefixes.
pub fn census() -> String {
    let rec = thread::current();
    let mut h = heap::lock_heap(rec);
    unsafe { collect::finish_sweep(&mut h) };
    let mb = |x: usize| x as f64 / 1048576.0;
    // Exclude the diagnostic walk itself from the run's histogram.
    let mut cpu: Vec<_> = h.pauses.iter().map(|p| p.2).collect();
    let mut cpu_line = String::new();
    if !cpu.is_empty() && cpu.iter().any(|&c| c != 0) {
        let desched = h.pauses.iter().filter(|p| p.1.saturating_sub(p.2) > 500_000).count();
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
        // promoted garbage: per full cycle, bytes its sweep freed;
        // "waiting": old space now minus the last live size
        let pg: Vec<String> = h.promoted_garbage.iter().map(|&b| format!("{:.1}", mb(b))).collect();
        let old_now = h.used_lines.max(0) as usize * block::LINE_SIZE + h.large_bytes;
        cpu_line.push_str(&format!(
            "JDGC old promoted_objs={} promoted_garbage_mb=[{}] old_now_mb={:.1} last_live_mb={:.1} old_growth_since_mb={:.1} grown_in_place={}\n",
            h.promoted_objs,
            pg.join(","),
            mb(old_now),
            h.stats.live_bytes as f64 / 1048576.0,
            mb(old_now.saturating_sub(h.stats.live_bytes as usize)),
            h.stats.grown_in_place
        ));
        cpu_line.push_str(&conc::census_line());
        let sw = collect::STACK_WORDS.load(Ordering::Relaxed);
        let ss = collect::STACK_SCANS.load(Ordering::Relaxed).max(1);
        cpu_line.push_str(&format!(
            "JDGC stacks scans={} words={} words_per_scan={} delta_skipped={} delta_visited={} old_block_skips={} suspended_cached_words={} unchanged_skipped={} young_limit_kb={} bg_swept={} bg_fin_skips={} slow_locked={} dense_acq={} ysweep_fast={} ysweep_full={} ysweep_redo={}\n",
            collect::STACK_SCANS.load(Ordering::Relaxed),
            sw,
            sw / ss,
            collect::DELTA_SKIPPED.load(Ordering::Relaxed),
            collect::DELTA_VISITED.load(Ordering::Relaxed),
            collect::OLD_BLOCK_SKIPS.load(Ordering::Relaxed),
            collect::RANGE_CACHED_WORDS.load(Ordering::Relaxed),
            collect::STACK_SKIPPED.load(Ordering::Relaxed),
            h.young_limit >> 10,
            collect::BG_SWEPT.load(Ordering::Relaxed),
            collect::BG_FIN_SKIPS.load(Ordering::Relaxed),
            heap::SLOW_LOCKED.load(Ordering::Relaxed),
            heap::DENSE_ACQ.load(Ordering::Relaxed),
            collect::YSWEEP_FAST.load(Ordering::Relaxed),
            collect::YSWEEP_FULL.load(Ordering::Relaxed),
            collect::YSWEEP_REDO.load(Ordering::Relaxed),
        ));
        cpu_line.push_str(&format!(
            "JDGC lazy_sweep max={:.3}ms forced={}\n",
            h.stats.max_lazy_sweep_ns as f64 / 1e6, h.stats.forced_sweeps,
        ));
        cpu_line.push_str(&format!(
            "JDGC gcx5 weak_us(slots,cb1..)={:?} memlimit_mb={} memlimit_hits={} weak_skips={} range_prescans={} unaged_lazy={} unaged_remembered={} rem_young={} unaged_forced(sweep_end,pause)={:?}\n",
            collect::WEAK_NS.iter().map(|n| n.load(Ordering::Relaxed) / 1000).collect::<Vec<u64>>(),
            collect::memlimit().unwrap_or(0) >> 20,
            collect::MEMLIMIT_HITS.load(Ordering::Relaxed),
            WEAK_SKIPS.load(Ordering::Relaxed),
            collect::RANGE_PRESCANS.load(Ordering::Relaxed),
            collect::UNAGED_LAZY.load(Ordering::Relaxed),
            collect::UNAGED_PROMOTED.load(Ordering::Relaxed),
            collect::REM_YOUNG.load(Ordering::Relaxed),
            collect::UNAGED_FORCED.iter().map(|n| n.load(Ordering::Relaxed)).collect::<Vec<u64>>()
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
    let collect::Occupancy { free, partial: part, full, lines: used_lines, bytes: obj_bytes } = unsafe { collect::occupancy(&mut h) };
    let idx = heap::INDEX.read().unwrap_or_else(|e| e.into_inner());
    let prefix: usize = idx.large.values().map(|&s| heap::card_prefix(s)).sum();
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
    unsafe { collect::walk_heap(&mut h, |p| if keep(p) { out.push(Value(p as u64)) }) };
    out
}

/// Count allocated objects by their raw kind byte. The Ruby layer decides
/// which kinds are visible. No per-object callback crosses that boundary.
pub fn heap_kind_counts() -> [u64; 256] {
    let mut h = heap::lock_heap(thread::current());
    let mut counts = [0u64; 256];
    unsafe { collect::walk_heap(&mut h, |p| counts[(*p).kind_bits() as usize] += 1) };
    counts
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
    /// The collection is a young one (old objects neither die nor move).
    pub(crate) young: bool,
    /// `is_alive` saw a survivor that is not old.
    pub(crate) saw_young: core::cell::Cell<bool>,
    checked: core::cell::Cell<u64>,
    kept: core::cell::Cell<u64>,
    finalizers: core::cell::Cell<bool>,
}

/// gcx5: "may refer to a young object" state of one weak table, so that its
/// weak callback can skip young collections that cannot change it (the
/// seven runtime tables were walked in full in the terminating pause of
/// every young collection: 0.25-0.3 ms on Rails). Protocol:
/// * every insertion calls `touch` (or `touch_if_young(v)` for each object
///   the new entry refers to);
/// * the callback starts with `if cx.skip(&T) { return; }`, tests every
///   entry it keeps with `cx.is_alive`, and ends with `cx.done(&T)`.
/// `JDRUBY_GC_WEAK_YOUNG=0`: never skip.
pub struct WeakTable(core::sync::atomic::AtomicBool);
impl WeakTable {
    pub const fn new() -> WeakTable {
        WeakTable(core::sync::atomic::AtomicBool::new(true))
    }
    #[inline]
    pub fn touch(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    /// `touch` unless `v` is an immediate or an old object.
    #[inline]
    pub fn touch_if_young(&self, v: Value) {
        if v.is_heap() && unsafe { (*v.as_ptr()).flags } & (GC_MARK | GC_AGING | FL_STACK) != GC_MARK {
            self.touch();
        }
    }
}
fn weak_young_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_WEAK_YOUNG").map_or(true, |v| v != "0"))
}
/// Is `v` a heap object that a young collection may free (not old)? For
/// tables that keep a list of their young entries (`WeakCtx::young_gc`).
#[inline]
pub fn value_is_young(v: Value) -> bool {
    v.is_heap() && unsafe { (*v.as_ptr()).flags } & (GC_MARK | GC_AGING | FL_STACK) != GC_MARK
}
/// Weak-table walks skipped by `WeakCtx::skip`.
pub static WEAK_SKIPS: AtomicU64 = AtomicU64::new(0);
impl WeakCtx {
    /// Record Ruby finalizers scheduled by this weak processing pass.
    pub fn note_finalizer(&self) {
        self.finalizers.set(true);
    }
    /// True if table `t` cannot change in this collection (a young one, and
    /// no entry of `t` refers to a young object): the callback returns.
    pub fn skip(&self, t: &WeakTable) -> bool {
        let s = self.young && !t.0.load(Ordering::Relaxed) && weak_young_on();
        if s {
            WEAK_SKIPS.fetch_add(1, Ordering::Relaxed);
        }
        s
    }
    /// The collection is a young one and partial walks are allowed
    /// (`JDRUBY_GC_WEAK_YOUNG`): entries that refer to old objects only can
    /// neither die nor move, so a table that lists its young entries may
    /// examine just those.
    pub fn young_gc(&self) -> bool {
        self.young && weak_young_on()
    }
    /// After `is_alive(v)`: will `v` still be young after this collection
    /// (`value_is_young`)? Entries for which this holds stay listed.
    pub fn stays_young(&self, v: Value) -> bool {
        value_is_young(v)
    }
    /// End of a full walk of `t` (every kept entry went through `is_alive`).
    pub fn done(&self, t: &WeakTable) {
        t.0.store(!self.young || self.saw_young.get(), Ordering::Relaxed);
    }
    /// Valid only inside a weak callback.
    pub fn is_alive(&self, v: Value) -> bool {
        if !v.is_heap() {
            return true;
        }
        let f = unsafe { (*v.as_ptr()).flags };
        self.checked.set(self.checked.get() + 1);
        if f & (GC_MARK | GC_AGING | FL_STACK) == GC_MARK {
            self.kept.set(self.kept.get() + 1);
            return true;
        }
        let alive = f & (GC_MARK | FL_STACK) != 0 || unsafe { collect::is_fwd(v.as_ptr()) };
        if alive {
            self.kept.set(self.kept.get() + 1);
            self.saw_young.set(true);
        }
        alive
    }
    /// The current address of `v` (objects may have been evacuated by this
    /// collection): tables holding `v` must store this instead.
    pub fn forwarded(&self, v: Value) -> Value {
        if v.is_heap() && unsafe { collect::is_fwd(v.as_ptr()) } { unsafe { (*v.as_ptr()).class } } else { v }
    }
}
