//! Heap state, block supply, large objects and the allocation slow path.
//!
//! Invariants:
//! * `HEAP` (global lock) guards block lists, large-object bookkeeping and
//!   pacing; only slow paths and collections take it, always via
//!   `lock_heap` so a waiting mutator counts as stopped.
//! * `INDEX` maps addresses to chunks and large objects. It is written only
//!   with the heap lock held; readers (`is_heap_object`) never safepoint
//!   while holding it.
//! * A block is in at most one of: a thread's TLAB (as `block` or overflow
//!   block), `free`, `recyclable`. After a collection every TLAB is empty and
//!   the lists are rebuilt from `blocks`.
//! * Large objects (>= `LARGE_MIN`) are separate allocations, flagged
//!   `GC_LARGE`, never moved; `young_large` lists those allocated since the
//!   last collection.

use crate::block::*;
use crate::thread::{self, current, ThreadRec, Tlab};
use crate::{lock, Config, Stats, GC_BITS_MASK, GC_LARGE};
use jdruby_abi::{Header, Value};
use std::alloc::Layout;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock};

pub const LARGE_MIN: usize = 8 * 1024;
/// Objects bigger than this skip small holes and use the overflow block.
pub const MEDIUM_MIN: usize = LINE_SIZE;

/// Bounded chronological samples. Do not let instrumentation grow with
/// service uptime. Counters in Stats are independent of the sample window.
pub(crate) struct History<T> {
    data: VecDeque<T>,
    limit: usize,
}
impl<T> History<T> {
    pub(crate) const fn new(limit: usize) -> Self {
        assert!(limit > 0);
        Self { data: VecDeque::new(), limit }
    }
    pub(crate) fn push(&mut self, value: T) {
        if self.data.len() == self.limit {
            self.data.pop_front();
        }
        self.data.push_back(value);
    }
    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = &T> {
        self.data.iter()
    }
    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        self.data.back_mut()
    }
    pub(crate) fn clear(&mut self) {
        self.data.clear();
    }
    pub(crate) fn set_limit(&mut self, limit: usize) {
        assert!(limit > 0);
        self.limit = limit;
        self.data.drain(..self.data.len().saturating_sub(limit));
    }
}

pub struct Heap {
    pub cfg: Config,
    /// The public GC controls only suspend allocation-driven collections.
    /// A manual GC or a hard allocation limit can still reclaim memory.
    pub disabled: bool,
    pub allow_full_mark: bool,
    pub startup_stress: bool,
    pub blocks: Vec<usize>,
    pub free: Vec<usize>,
    pub recyclable: Vec<usize>,
    /// partial blocks below the sparse threshold (`LS_DENSE`, gcx2)
    pub dense: Vec<usize>,
    pub young_large: Vec<usize>,
    pub large_bytes: usize,
    pub young_alloc: usize,
    /// part of `young_alloc` that went to large objects (reset with it)
    pub young_large_alloc: usize,
    /// `young_large_alloc` when the running full cycle started
    pub cycle_start_large: usize,
    pub ext_at_gc: isize,
    pub young_limit: usize,
    /// Heap goal of the next full cycle (live x `growth_pct`).
    pub full_threshold: usize,
    /// Used bytes at which young pauses start the next full cycle: the
    /// goal minus what the mutator allocated during the last cycle (marking
    /// does not free anything, so a cycle must start that much earlier for
    /// the heap to peak near the goal).
    pub full_trigger: usize,
    /// Pacer (collect.rs `sweep_done_full`): current growth, full-cycle
    /// pause time since the last full cycle ended and when that was, bytes
    /// allocated during the last cycle.
    pub growth_pct: usize,
    pub full_gc_ns: u64,
    pub pacer_last: Option<std::time::Instant>,
    pub cycle_alloc: usize,
    pub need_full: bool,
    pub gc_count: u64,
    pub in_gc: bool,
    pub stats: Stats,
    pub freed_by_size: [u64; SIZE_CLASSES],
    pub ext_at_full: isize,
    pub full_allocated: u64,
    pub(crate) profile: crate::profile::Tracker,
    /// Blocks to sweep at the next young collection (`young` flag set).
    pub young_blocks: Vec<usize>,
    /// Lazy sweep: blocks and large objects still to sweep.
    pub sweep: Vec<usize>,
    pub sweep_large: Vec<usize>,
    /// The pending sweep follows a full cycle (pacing + page release at its end).
    pub sweep_full: bool,
    pub sweep_live_lines: usize,
    /// Bytes of large objects marked by the last full cycle (at its end).
    /// The cycle's live size uses this, not `large_bytes` at the end of the
    /// lazy sweep, which also holds every large object allocated meanwhile
    /// (array_ops: "live" 63-78 MB for ~25 MB marked, so the next cycle
    /// started only at 2x that).
    pub cycle_live_large: usize,
    /// `young_large_alloc` as of the last full-cycle slice (large-allocation
    /// assist, collect.rs `on_slow_path`).
    pub assist_large0: usize,
    /// `young_large_alloc` as of the last slice of the running young
    /// collection (gcx4: large-allocation assist of young slices).
    pub assist_large_y0: usize,
    /// A sweep list was set up since the last `trim_free` (collect.rs).
    pub trim_pending: bool,
    /// gcx3: wholly free blocks handed to the allocator since the last trim,
    /// and the decayed maximum of that (`retain_blocks`).
    pub free_taken: usize,
    pub free_demand: usize,
    /// Sum of used lines over all blocks as of their last sweep.
    pub used_lines: isize,
    pub cycle: crate::collect::Cycle,
    pub cycle_start_alloc: usize,
    pub next_slice: usize,
    pub pinned: Vec<*mut Header>,
    /// Old large buffers their single owner replaced (`retire_buffer`):
    /// freed by the next young collection unless a conservative root pins
    /// them or a card entry still names them (else they wait for it, or for
    /// a full cycle, which clears this list and sweeps them normally).
    pub retired: Vec<usize>,
    /// gcx2: small aged survivors of the last young collection whose mark
    /// bitmap bit is still set (the pending sweep must see them as live);
    /// `collect::unage_pending` clears the bits once every block is swept.
    pub aged_pending: Vec<usize>,
    /// gcx5: entries of `aged_pending` before this index have had their
    /// header pass (`collect::unage_headers`).
    pub aged_hdr: usize,
    /// Old large buffers replaced while a full cycle marks: already marked
    /// (black) by it, so it would keep them to the next cycle; its
    /// termination unmarks the unpinned ones, so its sweep frees them.
    pub retired_cycle: Vec<usize>,
    /// (kind, wall ns, collector thread CPU ns) for recent pauses.
    pub pauses: History<(u8, u64, u64)>,
    /// Evacuation candidates of the running full cycle (collect.rs
    /// "Evacuation"), and the slots found referring into them: heap slots
    /// (valid for the whole cycle) and non-heap slots (root providers; valid
    /// only within the pause that recorded them). `(slot, offset)`: the slot
    /// holds `object + offset` (0 for Values, 24 for buffer data pointers).
    pub evac_blocks: Vec<usize>,
    pub evac_slots: Vec<(usize, usize)>,
    pub evac_nh: Vec<(usize, usize)>,
    /// The running cycle executes in a single pause (`collect_locked` from
    /// idle): non-heap slots in payloads can be updated too.
    pub evac_stw: bool,
    /// Adaptive tenuring (collect.rs `collect_young`): the last young
    /// collection saw high survival, so this one promotes survivors at once
    /// instead of aging them (which would mark them in two pauses).
    pub tenure_all: bool,
    /// The last full sweep mostly encountered a growing, live working set.
    pub high_survival: bool,
    /// Read survivor headers for an aging young sweep or for an experimental
    /// moving or concurrent full mark. Latch this when scheduling the sweep
    /// since configuration can change before its last block is processed.
    pub sweep_aged: bool,
    /// All allocations, including exited threads, at the last collection.
    pub young_objs0: u64,
    /// Card value of cards kept dirty by the current/last young collection
    /// (alternates 2/3; collect.rs `scan_cards_from`).
    pub card_tag: u8,
    /// Old-space bytes (used lines + large) when the running/last full cycle
    /// started; with the cycle's live size this gives the promoted garbage
    /// it found (`promoted_garbage`: per finished full cycle, bytes).
    pub old_at_cycle: usize,
    pub promoted_garbage: History<usize>,
    /// Bytes freed so far by the running full sweep (blocks + large).
    pub full_freed: usize,
    /// Objects promoted by young collections (traced and not aged).
    pub promoted_objs: u64,
    /// The last full cycle found much promoted garbage: adaptive tenuring
    /// (`tenure_all`) stays off until a cycle finds little (collect.rs
    /// `adapt_tenure`, `sweep_done_full`).
    pub tenure_block: bool,
    /// gcx5: process RSS was within 10% of `JDRUBY_GC_MEMLIMIT` (or over
    /// it) at the last young collection (`collect::memlimit`).
    pub over_limit: bool,
    /// The world is stopped by this heap's holder (`pause_begin`..`pause_end`).
    pub in_pause: bool,
    /// Pause time of young pauses since the last young collection ended, and
    /// when it ended (collect.rs `adapt_young_limit`: young GC CPU share).
    pub young_gc_acc_ns: u64,
    pub young_end: Option<std::time::Instant>,
}
unsafe impl Send for Heap {}

impl Heap {
    const fn new() -> Heap {
        let cfg = Config::DEFAULT;
        Heap {
            disabled: false,
            allow_full_mark: true,
            startup_stress: false,
            blocks: Vec::new(),
            free: Vec::new(),
            recyclable: Vec::new(),
            dense: Vec::new(),
            young_large: Vec::new(),
            large_bytes: 0,
            young_alloc: 0,
            young_large_alloc: 0,
            cycle_start_large: 0,
            ext_at_gc: 0,
            young_limit: young_limit_for(&cfg),
            full_threshold: cfg.initial_heap,
            full_trigger: cfg.initial_heap,
            growth_pct: cfg.old_growth_pct,
            full_gc_ns: 0,
            pacer_last: None,
            cycle_alloc: 0,
            need_full: false,
            gc_count: 0,
            in_gc: false,
            stats: Stats::ZERO,
            freed_by_size: [0; SIZE_CLASSES],
            ext_at_full: 0,
            full_allocated: 0,
            profile: crate::profile::Tracker::new(),
            young_blocks: Vec::new(),
            sweep: Vec::new(),
            sweep_large: Vec::new(),
            sweep_full: false,
            sweep_live_lines: 0,
            cycle_live_large: 0,
            assist_large0: 0,
            assist_large_y0: 0,
            trim_pending: false,
            free_taken: 0,
            free_demand: 0,
            used_lines: 0,
            cycle: crate::collect::Cycle::Idle,
            cycle_start_alloc: 0,
            next_slice: 0,
            pinned: Vec::new(),
            retired: Vec::new(),
            aged_pending: Vec::new(),
            aged_hdr: 0,
            retired_cycle: Vec::new(),
            pauses: History::new(4096),
            evac_blocks: Vec::new(),
            evac_slots: Vec::new(),
            evac_nh: Vec::new(),
            evac_stw: false,
            tenure_all: false,
            high_survival: false,
            sweep_aged: true,
            young_objs0: 0,
            card_tag: 2,
            old_at_cycle: 0,
            promoted_garbage: History::new(1024),
            full_freed: 0,
            promoted_objs: 0,
            tenure_block: false,
            over_limit: false,
            in_pause: false,
            young_gc_acc_ns: 0,
            young_end: None,
            cfg,
        }
    }
    pub fn heap_bytes(&self) -> usize {
        self.blocks.len() * BLOCK_SIZE + self.large_bytes
    }
}

/// Largest young space (`adapt_young_limit` sizes it below this by the
/// pause target): `young_size` if set, else half the initial heap but at
/// least `YOUNG_MAX_DEFAULT` (8 MB; 16 MB was no faster on binary_trees and
/// doubles the worst young pause when survival jumps). A low-survival program then runs few young
/// collections (binary_trees: trees shorter-lived than 8 MB of allocation
/// die in the young space; 4 MB cost ~15% wall, bench/gc/README.md Round 7).
pub const YOUNG_MAX_DEFAULT: usize = 8 << 20;
pub const fn young_limit_for(cfg: &Config) -> usize {
    let l = if cfg.young_size != 0 {
        cfg.young_size
    } else if cfg.initial_heap / 2 > YOUNG_MAX_DEFAULT {
        cfg.initial_heap / 2
    } else {
        YOUNG_MAX_DEFAULT
    };
    if l < (256 << 10) { 256 << 10 } else { l }
}

pub struct Index {
    /// Sorted chunk start addresses.
    pub chunks: Vec<usize>,
    /// Large object start -> size. Insert/remove through `add_large` /
    /// `remove_large` (they keep `pages` in step).
    pub large: BTreeMap<usize, usize>,
    /// 1 MB address granules overlapped by a chunk or a large object.
    pub pages: PageSet,
}

/// Prefilter for `Index::find` (conservative stack words: most are small
/// integers, code and stack addresses): an open-addressing set of 1 MB
/// granule numbers with a use count each, so a word outside the heap costs
/// one multiply and one probe instead of a binary search over the chunks
/// plus a `BTreeMap` range lookup (perf1: `Index::find` 19% self + BTreeMap
/// 5.4% of the Rails server). Remove a key with its last mapping, so
/// transient large allocations cannot grow the table without bound.
pub struct PageSet {
    keys: Vec<usize>,
    counts: Vec<u32>,
    used: usize,
    /// Smallest / largest granule ever added: a word outside is rejected
    /// with two compares (most stack words: small integers, PIE code and
    /// stack addresses lie outside the heap's address span).
    pub(crate) lo: usize,
    pub(crate) hi: usize,
}

pub const PAGE_SHIFT: usize = 20;
/// Times a granule entered a `PageSet` (see `PageSet::add`).
pub static PAGES_GEN: AtomicU64 = AtomicU64::new(0);

impl PageSet {
    pub const fn new() -> PageSet {
        PageSet { keys: Vec::new(), counts: Vec::new(), used: 0, lo: usize::MAX, hi: 0 }
    }
    #[inline(always)]
    fn slot(k: usize, mask: usize) -> usize {
        ((k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as usize & mask
    }
    /// Is granule `k` (address >> PAGE_SHIFT) in use?
    #[inline(always)]
    pub fn contains(&self, k: usize) -> bool {
        if k < self.lo || k > self.hi {
            return false;
        }
        let n = self.keys.len();
        if n == 0 {
            return false;
        }
        let mask = n - 1;
        let mut i = Self::slot(k, mask);
        loop {
            let e = self.keys[i];
            if e == k + 1 {
                return self.counts[i] != 0;
            }
            if e == 0 {
                return false;
            }
            i = (i + 1) & mask;
        }
    }
    fn find_slot(&self, k: usize) -> usize {
        let mask = self.keys.len() - 1;
        let mut i = Self::slot(k, mask);
        while self.keys[i] != 0 && self.keys[i] != k + 1 {
            i = (i + 1) & mask;
        }
        i
    }
    fn add(&mut self, k: usize) {
        if (self.used + 1) * 2 > self.keys.len() {
            let old_k = core::mem::take(&mut self.keys);
            let old_c = core::mem::take(&mut self.counts);
            let n = (old_k.len() * 2).max(256);
            self.keys = vec![0; n];
            self.counts = vec![0; n];
            for (j, &e) in old_k.iter().enumerate() {
                if e != 0 {
                    let i = self.find_slot(e - 1);
                    self.keys[i] = e;
                    self.counts[i] = old_c[j];
                }
            }
        }
        let i = self.find_slot(k);
        if self.keys[i] == 0 {
            self.keys[i] = k + 1;
            self.used += 1;
        }
        self.lo = self.lo.min(k);
        self.hi = self.hi.max(k);
        if self.counts[i] == 0 {
            // a granule (re)enters the set: stack words classified "not a
            // heap granule" (collect.rs `scan_words_delta`) are stale
            PAGES_GEN.fetch_add(1, Ordering::Relaxed);
        }
        self.counts[i] += 1;
    }
    fn remove(&mut self, k: usize) {
        if self.keys.is_empty() {
            return;
        }
        let mut hole = self.find_slot(k);
        if self.keys[hole] == 0 {
            return;
        }
        self.counts[hole] -= 1;
        if self.counts[hole] != 0 {
            return;
        }
        self.used -= 1;
        // Close a linear-probing cluster without tombstones. Only move a
        // key when its path from its home slot goes through the hole.
        let mask = self.keys.len() - 1;
        let mut j = (hole + 1) & mask;
        while self.keys[j] != 0 {
            let home = Self::slot(self.keys[j] - 1, mask);
            if (hole.wrapping_sub(home) & mask) < (j.wrapping_sub(home) & mask) {
                self.keys[hole] = self.keys[j];
                self.counts[hole] = self.counts[j];
                hole = j;
            }
            j = (j + 1) & mask;
        }
        self.keys[hole] = 0;
        self.counts[hole] = 0;
        // Stale bounds can only add probes. Page misses stay valid until
        // the next insertion, which advances PAGES_GEN.
        if self.used == 0 {
            self.lo = usize::MAX;
            self.hi = 0;
        }
    }
    fn add_range(&mut self, a: usize, len: usize) {
        for k in (a >> PAGE_SHIFT)..=((a + len.max(1) - 1) >> PAGE_SHIFT) {
            self.add(k);
        }
    }
    fn remove_range(&mut self, a: usize, len: usize) {
        for k in (a >> PAGE_SHIFT)..=((a + len.max(1) - 1) >> PAGE_SHIFT) {
            self.remove(k);
        }
    }
}

#[cfg(test)]
mod page_tests {
    use super::PageSet;

    #[test]
    fn last_unmap_closes_wrapped_probe_chains() {
        let mut pages = PageSet::new();
        let keys: Vec<_> = (1..).filter(|&k| PageSet::slot(k, 255) == 255).take(6).collect();
        for &k in &keys {
            pages.add(k);
        }
        pages.add(keys[4]);
        for i in [0, 2, 5] {
            pages.remove(keys[i]);
            assert!(!pages.contains(keys[i]));
        }
        pages.remove(keys[4]);
        assert_eq!(pages.used, 3);
        for i in [4, 3, 1] {
            assert!(pages.contains(keys[i]));
            pages.remove(keys[i]);
        }
        assert_eq!(pages.used, 0);
    }

    #[test]
    fn table_tracks_peak_occupancy_across_mapping_churn() {
        let mut pages = PageSet::new();
        for k in 0..400 {
            pages.add(k);
        }
        let capacity = pages.keys.len();
        for k in 400..50_000 {
            pages.remove(k - 400);
            pages.add(k);
            assert!(!pages.contains(k - 400));
            assert!(pages.contains(k - 399));
            assert!(pages.contains(k));
        }
        assert_eq!(pages.used, 400);
        assert_eq!(pages.keys.len(), capacity);
    }
}

pub static HEAP: Mutex<Heap> = Mutex::new(Heap::new());
pub static INDEX: RwLock<Index> = RwLock::new(Index { chunks: Vec::new(), large: BTreeMap::new(), pages: PageSet::new() });
/// Writers waiting for `INDEX` (rt24): a concurrent marker holding the read
/// lock checks this every 64 traced objects and lets the writer in (before:
/// every 2048, and binary_trees' mutator waited ~100 ms in `grow`).
pub static INDEX_WRITERS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
pub fn index_write() -> std::sync::RwLockWriteGuard<'static, Index> {
    if let Ok(g) = INDEX.try_write() {
        return g;
    }
    INDEX_WRITERS.fetch_add(1, Ordering::SeqCst);
    let t = std::time::Instant::now();
    let g = INDEX.write().unwrap_or_else(|e| e.into_inner());
    INDEX_WAIT_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    INDEX_WAITS.fetch_add(1, Ordering::Relaxed);
    INDEX_WRITERS.fetch_sub(1, Ordering::SeqCst);
    g
}
/// Diagnostics: contended `index_write` calls and their wait (census line).
pub static INDEX_WAIT_NS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static INDEX_WAITS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
pub static EXTERNAL: AtomicIsize = AtomicIsize::new(0);
pub static FLUSHED_OBJECTS: AtomicU64 = AtomicU64::new(0);
/// gcx3: copies of `stats.allocated_objects` / `stats.total_pause_ns` for the
/// readers `total_allocated_objects` / `total_pause_ns` (lib.rs):
/// Rails reads GC.stat(:total_allocated_objects) and GC.total_time around
/// every instrumented event (thousands per second); `stats()` takes the heap
/// lock and clones the whole struct.
pub static STAT_ALLOC_OBJS: AtomicU64 = AtomicU64::new(0);
pub static STAT_PAUSE_NS: AtomicU64 = AtomicU64::new(0);
pub static GLOBAL_REMSET: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// A background sweeper must give a blocked allocator a chance to run.
pub(crate) static MUTATOR_WAITERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Take the heap lock; while waiting, the thread counts as stopped.
pub fn lock_heap(rec: *mut ThreadRec) -> MutexGuard<'static, Heap> {
    match HEAP.try_lock() {
        Ok(g) => return g,
        Err(std::sync::TryLockError::Poisoned(e)) => return e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {}
    }
    if rec.is_null() {
        return lock(&HEAP);
    }
    unsafe {
        MUTATOR_WAITERS.fetch_add(1, Ordering::Release);
        thread::enter_blocking(rec);
        let g = lock(&HEAP);
        MUTATOR_WAITERS.fetch_sub(1, Ordering::Release);
        thread::leave_blocking(rec);
        g
    }
}

impl Index {
    #[inline]
    pub fn chunk_of(&self, a: usize) -> Option<usize> {
        let i = self.chunks.partition_point(|&c| c <= a);
        if i == 0 {
            return None;
        }
        let c = self.chunks[i - 1];
        if a < c + CHUNK_SIZE { Some(c) } else { None }
    }
    pub fn add_chunk(&mut self, at: usize, c: usize) {
        self.chunks.insert(at, c);
        self.pages.add_range(c, CHUNK_SIZE);
    }
    pub fn add_large(&mut self, p: usize, size: usize) {
        self.large.insert(p, size);
        self.pages.add_range(p, size);
    }
    pub fn remove_large(&mut self, p: usize) -> Option<usize> {
        let sz = self.large.remove(&p)?;
        self.pages.remove_range(p, sz);
        Some(sz)
    }
    /// Object containing `a` (exact start only unless `interior`).
    #[inline]
    pub unsafe fn find(&self, a: usize, interior: bool) -> Option<*mut Header> {
        if !self.pages.contains(a >> PAGE_SHIFT) {
            return None;
        }
        if self.chunk_of(a).is_some() {
            let b = block_of(a);
            if a - b < DATA_START {
                return None;
            }
            let g = granule(a);
            if !interior {
                return if a & 7 == 0 && bm_get(b, OFF_START_BM, g) { Some(a as *mut Header) } else { None };
            }
            let s = find_start_before(b, g)?;
            if find_end(b, s) >= g { Some((b + s * GRANULE) as *mut Header) } else { None }
        } else {
            let (&s, &sz) = self.large.range(..=a).next_back()?;
            if a == s || (interior && a < s + sz) { Some(s as *mut Header) } else { None }
        }
    }
}

fn large_layout(size: usize) -> Layout {
    Layout::from_size_align(size, 16).expect("JDGC: bad large size")
}

fn oom(h: &Heap, want: usize) -> ! {
    eprintln!(
        "JDGC: out of memory (heap {} bytes, max_heap {}, request {})",
        h.heap_bytes(),
        h.cfg.max_heap,
        want
    );
    std::process::abort()
}

/// Zeroed, `BLOCK_SIZE`-aligned memory for one chunk (0 on failure). On
/// Linux chunks are mapped directly (not through the global allocator), so
/// `release_block` can return free blocks' pages to the OS and the pacer's
/// goal bounds what stays resident. `JDRUBY_GC_THP` (default 1): chunks
/// come in 2 MiB-aligned pairs marked `MADV_HUGEPAGE`, so the heap is
/// populated with transparent huge pages (one fault per 2 MiB, fewer TLB
/// misses: binary_trees ran 12% slower on 4 KiB pages); a released block
/// splits its huge page. `JDRUBY_GC_THP=0`: 4 KiB pages
/// (`MADV_NOHUGEPAGE`), resident only when touched.
unsafe fn map_chunk() -> usize {
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
            fn munmap(addr: *mut u8, len: usize) -> i32;
            fn madvise(addr: *mut u8, len: usize, advice: i32) -> i32;
        }
        const PROT_RW: i32 = 3;
        const MAP_PRIVATE_ANON: i32 = 0x02 | 0x20;
        const MADV_HUGEPAGE: i32 = 14;
        const MADV_NOHUGEPAGE: i32 = 15;
        // second chunk of the last huge-page pair (heap lock held)
        static mut SPARE: usize = 0;
        let thp = thp_on();
        if SPARE != 0 {
            let c = SPARE;
            SPARE = 0;
            return c;
        }
        let unit = if thp { 2 * CHUNK_SIZE } else { CHUNK_SIZE };
        let align = if thp { unit } else { BLOCK_SIZE };
        let len = unit + align;
        let p = mmap(core::ptr::null_mut(), len, PROT_RW, MAP_PRIVATE_ANON, -1, 0);
        if p as isize == -1 || p.is_null() {
            return 0;
        }
        let a = p as usize;
        let c = (a + align - 1) & !(align - 1);
        if c > a {
            munmap(p, c - a);
        }
        let end = a + len;
        if end > c + unit {
            munmap((c + unit) as *mut u8, end - (c + unit));
        }
        madvise(c as *mut u8, unit, if thp { MADV_HUGEPAGE } else { MADV_NOHUGEPAGE });
        if thp {
            SPARE = c + CHUNK_SIZE;
        }
        c
    }
    #[cfg(not(target_os = "linux"))]
    {
        let lay = Layout::from_size_align(CHUNK_SIZE, BLOCK_SIZE).unwrap();
        std::alloc::alloc_zeroed(lay) as usize
    }
}

fn thp_on() -> bool {
    static THP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *THP.get_or_init(|| std::env::var("JDRUBY_GC_THP").map_or(true, |v| v != "0"))
}

/// Return the data pages of free block `b` to the OS (metadata stays; the
/// pages read as zero when touched again). Linux only.
pub(crate) unsafe fn release_block(b: usize) -> bool {
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn madvise(addr: *mut u8, len: usize, advice: i32) -> i32;
        }
        let lo = (b + DATA_START + 4095) & !4095;
        madvise(lo as *mut u8, b + BLOCK_SIZE - lo, 4 /* MADV_DONTNEED */) == 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = b;
        false
    }
}

/// Add a chunk of fresh blocks to `free`. Returns false if `max_heap` forbids it.
pub(crate) unsafe fn grow(h: &mut Heap) -> bool {
    if CHUNK_SIZE > h.cfg.max_heap.saturating_sub(h.heap_bytes()) {
        return false;
    }
    let c = map_chunk();
    if c == 0 {
        return false;
    }
    for i in (0..BLOCKS_PER_CHUNK).rev() {
        let b = c + i * BLOCK_SIZE;
        init_block(b);
        // untouched data pages are not resident (mapped chunk, 4 KiB pages)
        *released_flag(b) = RF_FRESH; // all data zero (fresh mapping)
        if cfg!(target_os = "linux") && !thp_on() {
            *released_flag(b) = 2;
        }
        h.blocks.push(b);
        *list_state(b) = LS_FREE;
        h.free.push(b);
    }
    h.stats.peak_heap_bytes = h.stats.peak_heap_bytes.max(h.heap_bytes() as u64);
    let mut idx = index_write();
    let at = idx.chunks.partition_point(|&x| x < c);
    idx.add_chunk(at, c);
    true
}

/// gcx2: free lines below which a partial block is "dense" (`LS_DENSE`):
/// `JDRUBY_GC_DENSE_LINES` (0 = off: every partial block is recyclable).
pub fn dense_lines() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("JDRUBY_GC_DENSE_LINES").ok().and_then(|v| v.parse().ok()).unwrap_or(DENSE_LINES_DEFAULT).min(USABLE_LINES)
    })
}
pub const DENSE_LINES_DEFAULT: usize = 64;
/// Dense blocks handed to the allocator (stats).
pub static DENSE_ACQ: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// Allocation slow paths that took the heap lock / holes handed out (stats).
pub static SLOW_LOCKED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Last resort for overflow allocation at the heap limit. Free bytes
/// need not be contiguous. Leave unsuitable blocks on their current
/// lists, available to other sizes.
#[cold]
unsafe fn take_overflow_span(list: &mut Vec<usize>, state: u8, size: usize) -> Option<(usize, usize, usize)> {
    for i in (0..list.len()).rev() {
        let b = list[i];
        if *list_state(b) != state || (*free_lines(b) as usize) * LINE_SIZE < size {
            continue;
        }
        let marks = line_marks(b);
        let mut first = META_LINES;
        while first < LINES {
            while first < LINES && *marks.add(first) != 0 {
                first += 1;
            }
            let mut end = first;
            while end < LINES && *marks.add(end) == 0 {
                end += 1;
            }
            if (end - first) * LINE_SIZE >= size {
                list.swap_remove(i);
                *list_state(b) = LS_NONE;
                return Some((b, b + first * LINE_SIZE, b + end * LINE_SIZE));
            }
            first = end;
        }
    }
    None
}

#[test]
fn overflow_at_heap_limit_preserves_adjacent_objects() {
    unsafe {
        let layout = Layout::from_size_align(BLOCK_SIZE, BLOCK_SIZE).unwrap();
        for state in [LS_RECYCLABLE, LS_DENSE] {
            let b = std::alloc::alloc_zeroed(layout) as usize;
            assert_ne!(b, 0);
            init_block(b);
            let marks = line_marks(b);
            // One isolated line followed by an occupied line and a run
            // of three free lines. The rest of the block is occupied.
            core::ptr::write_bytes(marks.add(META_LINES + 5), 1, USABLE_LINES - 5);
            *marks.add(META_LINES + 1) = 1;
            *free_lines(b) = 4;
            *list_state(b) = state;
            let left = b + DATA_START + LINE_SIZE;
            let right = left + 4 * LINE_SIZE;
            for p in [left, right] {
                *(p as *mut u64) = 0x1234;
                bm_set(b, OFF_START_BM, granule(p));
                bm_set(b, OFF_MARK_BM, granule(p));
            }
            let mut h = Heap::new();
            h.cfg.max_heap = BLOCK_SIZE;
            h.blocks.push(b);
            let list = if state == LS_RECYCLABLE { &mut h.recyclable } else { &mut h.dense };
            list.push(b);
            assert!(take_overflow_span(list, state, 4 * LINE_SIZE).is_none());
            assert_eq!(list.as_slice(), &[b]);
            let (got, s, e) = acquire_block(&mut h, 2 * LINE_SIZE);
            assert_eq!((got, s, e), (b, left + LINE_SIZE, right));
            prepare_hole(s, e);
            assert_eq!(*list_state(b), LS_NONE);
            assert_eq!(h.young_blocks, [b]);
            for p in [left, right] {
                assert_eq!(*(p as *const u64), 0x1234);
                assert!(bm_get(b, OFF_START_BM, granule(p)));
                assert!(bm_get(b, OFF_MARK_BM, granule(p)));
            }
            std::alloc::dealloc(b as *mut u8, layout);
        }
    }
}

/// Return a block and the usable overflow span. Small requests pass
/// zero and use next_hole to walk the block themselves.
unsafe fn acquire_block(h: &mut Heap, overflow: usize) -> (usize, usize, usize) {
    let want_free = overflow != 0;
    let mut collected = false;
    let mut swept = 0;
    loop {
        // on_slow_path already paid a sweep installment. Reuse any space
        // that it or a helper released before paying for more blocks.
        let mut b = None;
        let mut span = None;
        if !want_free {
            b = pop_list(&mut h.recyclable, LS_RECYCLABLE);
        }
        if b.is_none() {
            b = pop_list(&mut h.free, LS_FREE);
            if b.is_some() {
                h.free_taken += 1;
            }
        }
        if b.is_none() {
            // A full sweep can have thousands of completely live blocks in
            // a row. Walking all of them on one refill stalled applications
            // for tens of ms, outside the recorded stop-the-world pauses.
            // Grow by one chunk after eight fruitless attempts, unless
            // memory pressure or the configured maximum forbids growth.
            if swept < 8 && !h.sweep.is_empty() {
                let nb = h.sweep.pop().unwrap();
                crate::collect::sweep_block_now(h, nb);
                swept += 1;
                continue;
            }
            // gcx2: dense blocks (small holes) only before the heap grows
            if !want_free {
                b = pop_list(&mut h.dense, LS_DENSE);
                if b.is_some() {
                    DENSE_ACQ.fetch_add(1, Ordering::Relaxed);
                }
            }
            if b.is_none() {
                if (!h.over_limit || h.sweep.is_empty()) && grow(h) {
                    continue;
                }
                if let Some(nb) = h.sweep.pop() {
                    crate::collect::sweep_block_now(h, nb);
                    continue;
                }
                if want_free {
                    // Never pass an entire partial block to prepare_hole.
                    // It clears both the object data and the allocation bits.
                    if let Some((partial, s, e)) = take_overflow_span(&mut h.recyclable, LS_RECYCLABLE, overflow)
                        .or_else(|| take_overflow_span(&mut h.dense, LS_DENSE, overflow))
                    {
                        b = Some(partial);
                        span = Some((s, e));
                    }
                }
            }
        }
        if let Some(b) = b {
            if *young(b) == 0 {
                *young(b) = 1;
                h.young_blocks.push(b);
            }
            // remembered until its first hole: known-zero data is not cleared
            *released_flag(b) = match *released_flag(b) {
                2 => RF_ACQ_RELEASED,
                RF_FRESH => RF_ACQ_ZERO,
                _ => 0,
            };
            h.young_alloc += *free_lines(b) as usize * LINE_SIZE;
            let (s, e) = span.unwrap_or((b + DATA_START, b + BLOCK_SIZE));
            return (b, s, e);
        }
        if collected {
            oom(h, BLOCK_SIZE)
        }
        collected = true;
        crate::collect::collect_locked(h, true);
    }
}

pub(crate) unsafe fn pop_list(l: &mut Vec<usize>, state: u8) -> Option<usize> {
    while let Some(b) = l.pop() {
        if *list_state(b) == state {
            *list_state(b) = LS_NONE;
            return Some(b);
        }
    }
    None
}

fn refill_lines(h: &Heap) -> usize {
    if h.cfg.stress {
        2
    } else if crate::collect::short_refills(h) {
        4096 / LINE_SIZE
    } else if h.sweep_full && !h.sweep.is_empty() {
        // Spread the remaining work across the space available before
        // the next allocation would have to drain the entire sweep.
        // Plan for eight blocks per refill (half a large batch). The
        // charge for the current block was already made by acquire_block.
        let left = h.young_limit.saturating_mul(4).saturating_sub(h.young_alloc);
        let refills = h.sweep.len().div_ceil(8);
        (left / LINE_SIZE / refills).clamp(1024 / LINE_SIZE, LINES)
    } else {
        LINES
    }
}

#[test]
fn sweep_work_is_spread_over_remaining_nursery_space() {
    let mut h = Heap::new();
    h.young_limit = 2 << 20;
    h.sweep.resize(16_384, 0);
    assert_eq!(refill_lines(&h), LINES);
    h.sweep_full = true;
    assert_eq!(refill_lines(&h) * LINE_SIZE, 4096);
    h.young_alloc = 4 << 20;
    assert_eq!(refill_lines(&h) * LINE_SIZE, 2048);
    h.young_alloc = 8 << 20;
    assert_eq!(refill_lines(&h) * LINE_SIZE, 1024);
    h.sweep.clear();
    assert_eq!(refill_lines(&h), LINES);
}

#[test]
fn marking_pressure_subdivides_a_block_without_losing_free_lines() {
    use crate::collect::Cycle;
    let mut h = Heap::new();
    h.full_threshold = 8 << 20;
    h.young_limit = 1 << 20;
    h.cycle_start_alloc = 3 << 20;
    h.young_alloc = h.cycle_start_alloc + h.full_threshold;
    assert_eq!(refill_lines(&h), LINES);
    h.cycle = Cycle::Marking { stack: vec![], ranges: vec![], attempts: 0, roots_pending: false };
    h.young_large_alloc = 4 << 20;
    assert_eq!(refill_lines(&h), LINES, "discount large buffers");
    h.young_large_alloc = 0;
    let cap = refill_lines(&h);
    assert_eq!(cap * LINE_SIZE, 4096);
    unsafe {
        let layout = Layout::from_size_align(BLOCK_SIZE, BLOCK_SIZE).unwrap();
        let b = std::alloc::alloc_zeroed(layout) as usize;
        assert_ne!(b, 0);
        init_block(b);
        let mut t = Tlab { block: b, next_line: META_LINES, ..Tlab::default() };
        let mut end = b + DATA_START;
        while next_hole(&mut t, MEDIUM_MIN, cap) {
            assert_eq!(t.cursor, end);
            assert!((MEDIUM_MIN..=4096).contains(&(t.limit - t.cursor)));
            end = t.limit;
        }
        assert_eq!(end, b + BLOCK_SIZE);
        std::alloc::dealloc(b as *mut u8, layout);
    }
    h.cycle = Cycle::Idle;
    assert_eq!(refill_lines(&h), LINES);
    h.cfg.stress = true;
    assert_eq!(refill_lines(&h), 2);
}

/// Next hole of the TLAB's block that fits `size`; false if the block is done.
pub(crate) unsafe fn next_hole(t: *mut Tlab, size: usize, max_lines: usize) -> bool {
    let b = (*t).block;
    if b == 0 {
        return false;
    }
    let lm = line_marks(b);
    let mut i = (*t).next_line;
    loop {
        while i < LINES && *lm.add(i) != 0 {
            i += 1;
        }
        if i >= LINES {
            (*t).block = 0;
            (*t).next_line = LINES;
            return false;
        }
        let mut j = i;
        let cap = i + max_lines;
        while j < LINES && j < cap && *lm.add(j) == 0 {
            j += 1;
        }
        let (s, e) = (b + i * LINE_SIZE, b + j * LINE_SIZE);
        i = j;
        if e - s >= size {
            (*t).next_line = j;
            prepare_hole(s, e);
            (*t).cursor = s;
            (*t).limit = e;
            (*t).hole_start = s;
            (*t).recorded = s;
            return true;
        }
    }
}

/// Record the end bits of the objects bump-allocated since the last close
/// (both regions of the TLAB). Called by the TLAB's owner when it leaves a
/// region, and for every thread at the start of every pause, so collector
/// code (sweep, interior-pointer lookup) always sees complete end bits.
/// Invariant: `[recorded, cursor)` is a run of adjacent objects with start
/// bits set, so each one ends right before the next start, the last one at
/// `cursor`.
pub unsafe fn close_tlab(t: *mut Tlab) {
    let t = &mut *t;
    if t.recorded != 0 && t.cursor > t.recorded {
        record_ends(t.recorded, t.cursor);
    }
    t.recorded = t.cursor;
    if t.ov_recorded != 0 && t.ov_cursor > t.ov_recorded {
        record_ends(t.ov_recorded, t.ov_cursor);
    }
    t.ov_recorded = t.ov_cursor;
}

unsafe fn record_ends(lo: usize, hi: usize) {
    let b = block_of(lo);
    let counts = &mut *size_counts(b);
    let mut seen = *sizes_seen(b);
    let g0 = granule(lo);
    let g1 = (hi - b) / GRANULE;
    let mut prev = usize::MAX;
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
            if prev != usize::MAX {
                bm_set(b, OFF_END_BM, g - 1);
                let class = size_class(g - prev);
                counts[class] += 1;
                seen |= 1 << class;
            }
            prev = g;
        }
        wi += 1;
    }
    if prev != usize::MAX {
        bm_set(b, OFF_END_BM, g1 - 1);
        let class = size_class(g1 - prev);
        counts[class] += 1;
        *sizes_seen(b) = seen | (1 << class);
    }
}

/// The world is stopped. THREADS serializes moving counts to the global
/// total with snapshots and thread exit.
pub fn retire(h: &mut Heap, _threads: &thread::Threads, t: *mut Tlab) {
    unsafe {
        close_tlab(t);
        let t = &mut *t;
        h.stats.allocated_bytes += (t.cursor - t.hole_start) as u64 + (t.ov_cursor - t.ov_start) as u64 + t.acc_bytes as u64;
        h.stats.allocated_objects += t.count.load(Ordering::Relaxed);
        STAT_ALLOC_OBJS.store(h.stats.allocated_objects, Ordering::Relaxed);
        *t = Tlab::default();
    }
}

#[inline(always)]
pub unsafe fn init_obj(p: usize, size: usize, flags: u64, class: Value) -> *mut Header {
    let _ = size;
    let b = block_of(p);
    // only the start bit: end bits are derived when the region is closed
    bm_set(b, OFF_START_BM, granule(p));
    if crate::FINALIZE[(flags & 0xff) as usize].load(Ordering::Relaxed) != 0 {
        *fin_flag(b) = 1;
        fin_line_set(b, p);
    }
    let h = p as *mut Header;
    (*h).flags = flags & !GC_BITS_MASK;
    (*h).class = class;
    h
}

/// Line mark of a line handed to a TLAB during concurrent marking (conc.rs
/// FRESH): nonzero = in use for the allocator, recomputed by the sweep.
pub(crate) const LM_FRESH: u8 = 2;

/// Tag the lines of `[s, e)` fresh (concurrent marking).
pub(crate) unsafe fn tag_fresh(s: usize, e: usize) {
    if e <= s {
        return;
    }
    let b = block_of(s);
    let lm = line_marks(b);
    for l in (s - b) / LINE_SIZE..((e - 1 - b) / LINE_SIZE + 1).min(LINES) {
        *lm.add(l) = LM_FRESH;
    }
}

/// Marking starts: what an open TLAB region still hands out is fresh (the
/// line holding the cursor too: its objects so far are marked by pauses).
pub(crate) unsafe fn tag_fresh_tlab(t: &Tlab) {
    if t.limit != 0 && t.cursor < t.limit {
        tag_fresh(t.cursor, t.limit);
    }
    if t.ov_limit != 0 && t.ov_cursor < t.ov_limit {
        tag_fresh(t.ov_cursor, t.ov_limit);
    }
}

/// Lock-free in-block hole switch in `alloc_slow` (set by `init`: off under
/// stress). Default OFF (JDRUBY_GC_LOCAL_HOLES=1 on): Rails lane A/B 3
/// rounds was neutral (req/s 51.4/52.0/52.0 vs 52.2/51.4/52.9) and lazy
/// sweep time rose ~8%.
pub static LOCAL_HOLES: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

// The header, card table and any page alignment must all fit in one
// addressable allocation. In particular usize::MAX cannot round up to 0.
pub(crate) fn object_size(size: usize) -> Option<usize> {
    let size = size.max(16).checked_add(7)? & !7;
    (size <= isize::MAX as usize - card_prefix(size) - 4095).then_some(size)
}

#[cold]
#[inline(never)]
pub unsafe fn alloc_slow(size: usize, flags: u64, class: Value) -> *mut Header {
    let Some(size) = object_size(size) else {
        eprintln!("JDGC: unrepresentable allocation of {size} bytes");
        std::process::abort();
    };
    let rec = current();
    if rec.is_null() {
        eprintln!("JDGC: allocation from a thread that is not registered (call jdruby_gc::register_thread)");
        std::process::abort();
    }
    if thread::REQUESTED.load(Ordering::Acquire) {
        thread::park(rec);
    }
    let t: *mut Tlab = &mut (*rec).tlab;
    if size < LARGE_MIN {
        if (*t).cursor + size <= (*t).limit && (*t).limit != 0 {
            let p = (*t).cursor;
            (*t).cursor += size;
            (*t).note_alloc();
            return init_obj(p, size, flags, class);
        }
        if size > MEDIUM_MIN && (*t).ov_cursor + size <= (*t).ov_limit && (*t).ov_limit != 0 {
            let p = (*t).ov_cursor;
            (*t).ov_cursor += size;
            (*t).note_alloc();
            return init_obj(p, size, flags, class);
        }
    }
    // rt24: the next hole of the TLAB's own block needs no heap lock (only
    // the owner touches the block; young_alloc was charged when the block
    // was acquired). The unlock of the heap mutex was 70% of alloc_slow on
    // Rails. Not during concurrent marking (FRESH tagging) or stress.
    // A free line immediately after our limit means a deliberately
    // shortened region. Return to the collector before using the rest.
    if size <= MEDIUM_MIN && (*t).block != 0 && LOCAL_HOLES.load(Ordering::Relaxed)
        && !crate::conc::FRESH.load(Ordering::Relaxed) && (*t).next_line < LINES
        && *line_marks((*t).block).add((*t).next_line) != 0
    {
        (*t).acc_bytes += (*t).cursor - (*t).hole_start;
        close_tlab(t);
        (*t).cursor = 0;
        (*t).limit = 0;
        (*t).hole_start = 0;
        if next_hole(t, size, LINES) {
            let p = (*t).cursor;
            (*t).cursor += size;
            (*t).note_alloc();
            return init_obj(p, size, flags, class);
        }
    }
    drain_unmaps(rec);
    SLOW_LOCKED.fetch_add(1, Ordering::Relaxed);
    let mut g = lock_heap(rec);
    if (*t).acc_bytes != 0 {
        g.stats.allocated_bytes += core::mem::take(&mut (*t).acc_bytes) as u64;
    }
    let h = &mut *g;
    crate::collect::on_slow_path(h);
    if size >= LARGE_MIN {
        // A collection can retire our TLAB on any refill. Count only
        // after success, so its allocation watermark is exact.
        let p = alloc_large(h, size, flags, class);
        (*t).note_alloc();
        return p;
    }
    if size > MEDIUM_MIN {
        h.stats.allocated_bytes += ((*t).ov_cursor - (*t).ov_start) as u64;
        close_tlab(t);
        // The refill can collect and retire this TLAB. The outgoing
        // overflow region has already been charged above.
        (*t).ov_start = 0;
        (*t).ov_cursor = 0;
        (*t).ov_limit = 0;
        (*t).ov_recorded = 0;
        let (_, s, e) = acquire_block(h, size);
        prepare_hole(s, e);
        if crate::conc::FRESH.load(Ordering::Relaxed) {
            tag_fresh(s, e);
        }
        (*t).ov_cursor = s + size;
        (*t).ov_limit = e;
        (*t).ov_start = s;
        (*t).ov_recorded = s;
        (*t).note_alloc();
        return init_obj(s, size, flags, class);
    }
    loop {
        h.stats.allocated_bytes += ((*t).cursor - (*t).hole_start) as u64;
        close_tlab(t);
        (*t).cursor = 0;
        (*t).limit = 0;
        (*t).hole_start = 0;
        if next_hole(t, size, refill_lines(h)) {
            if crate::conc::FRESH.load(Ordering::Relaxed) {
                tag_fresh((*t).cursor, (*t).limit);
            }
            let p = (*t).cursor;
            (*t).cursor += size;
            (*t).note_alloc();
            return init_obj(p, size, flags, class);
        }
        let (b, _, _) = acquire_block(h, 0);
        // acquire_block may have collected and retired our TLAB.
        (*t).block = b;
        (*t).next_line = META_LINES;
    }
}

unsafe fn alloc_large(h: &mut Heap, size: usize, flags: u64, class: Value) -> *mut Header {
    if size > h.cfg.max_heap.saturating_sub(h.heap_bytes()) {
        crate::collect::collect_locked(h, true);
        if size > h.cfg.max_heap.saturating_sub(h.heap_bytes()) {
            oom(h, size);
        }
    }
    // Mapped large objects reserve address space for in-place growth
    // (`grow_large`): untouched pages cost no memory.
    let mut reserve = large_reserve(size);
    let mut pre = card_prefix(reserve);
    let mut base = if reserve > size { large_map_reserved(pre + reserve, pre + size) } else { core::ptr::null_mut() };
    if base.is_null() {
        // no reservation (off, small, or refused: RLIMIT_AS, overcommit
        // policy): plain mapping, growth copies
        reserve = size;
        pre = card_prefix(size);
        base = large_map(pre + size);
        if base.is_null() {
            // address space or commit limit: give back freed mappings still
            // queued for unmapping, then collect, before failing
            unmap_pending_now();
            base = large_map(pre + size);
            if base.is_null() {
                crate::collect::collect_locked(h, true);
                unmap_pending_now();
                base = large_map(pre + size);
            }
        }
    }
    if base.is_null() {
        oom(h, size);
    }
    let p = base.add(pre) as *mut Header;
    *(base.add(pre - 8) as *mut u64) = pre as u64;
    *(base.add(pre - 16) as *mut u64) = reserve as u64;
    (*p).flags = (flags & !GC_BITS_MASK) | GC_LARGE;
    (*p).class = class;
    h.large_bytes += size;
    h.stats.peak_heap_bytes = h.stats.peak_heap_bytes.max(h.heap_bytes() as u64);
    h.young_alloc += size;
    h.young_large_alloc += size;
    h.stats.allocated_bytes += size as u64;
    h.young_large.push(p as usize);
    if crate::conc::FRESH.load(Ordering::Relaxed) {
        crate::conc::fresh_large_add(p as usize);
    }
    crate::heap::index_write().add_large(p as usize, size);
    p
}

pub unsafe fn free_large(p: usize, size: usize) {
    let pre = *((p - 8) as *const u64) as usize;
    let reserve = (*((p - 16) as *const u64) as usize).max(size);
    large_unmap((p - pre) as *mut u8, pre + reserve);
}

/// Address space reserved for a large object of `size` bytes: mapped ones
/// (>= `large_map_min`) get `JDRUBY_GC_LARGE_RESERVE` x their size (default
/// 16, 1 = off) so `grow_large` can extend them in place (interleaved x3,
/// box: hash_ops peak 103-105 MB at 4, 88-89 at 8, 87-88 at 16; array_ops
/// 112-118 at 4, 138-150 at 8 (cycle timing), 94-95 at 16).
fn large_reserve(size: usize) -> usize {
    #[cfg(target_os = "linux")]
    {
        static F: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let f = *F.get_or_init(|| {
            if !crate::collect::mem_switch("GROW_IN_PLACE", true) {
                return 1;
            }
            // a finite address-space limit (`ulimit -v`): 16x reservations
            // would eat it and make unrelated mappings fail (box: libLLVM
            // could not be loaded under 1.2 GB) -> no reservations
            if as_limited() {
                return 1;
            }
            std::env::var("JDRUBY_GC_LARGE_RESERVE").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(16).clamp(1, 64)
        });
        let total = card_prefix(size) + size;
        if f > 1 && total >= large_map_min() {
            // Oversized growth reservations are optional. Fall back to
            // the checked request and let later growth copy as usual.
            let reserve = size.saturating_mul(f).saturating_add(4095) & !4095;
            return object_size(reserve).unwrap_or(size);
        }
    }
    size
}

/// Grow large object `p` to `new_size` bytes in place, inside the address
/// space reserved at allocation (`large_reserve`). The new bytes read as
/// zero (never touched), the card bytes of the new part are clean. Same
/// address, so nothing that refers to `p` changes; false if there is no
/// room (the caller copies into a new buffer as before).
pub unsafe fn grow_large(h: &mut Heap, p: usize, new_size: usize) -> bool {
    let o = p as *mut Header;
    if (*o).flags & GC_LARGE == 0 {
        return false;
    }
    let reserve = *((p - 16) as *const u64) as usize;
    let mut idx = crate::heap::index_write();
    let Some(&size) = idx.large.get(&p) else { return false };
    if new_size <= size {
        return new_size == size;
    }
    if new_size > reserve || reserve <= size || new_size - size > h.cfg.max_heap.saturating_sub(h.heap_bytes()) {
        return false;
    }
    // the reservation beyond the used part is PROT_NONE (not committed:
    // `large_map_reserved`): make the new part accessible first
    let pre = *((p - 8) as *const u64) as usize;
    if !large_commit(p - pre, pre + size, pre + new_size) {
        return false;
    }
    // The first partial page already belongs to this mapping. Keep that
    // reference and only register newly covered pages.
    let first = ((p + size - 1) >> PAGE_SHIFT) + 1;
    let last = (p + new_size - 1) >> PAGE_SHIFT;
    for k in first..=last {
        idx.pages.add(k);
    }
    idx.large.insert(p, new_size);
    drop(idx);
    let d = new_size - size;
    h.large_bytes += d;
    h.young_alloc += d;
    h.young_large_alloc += d;
    h.stats.allocated_bytes += d as u64;
    h.stats.grown_in_place += 1;
    h.stats.peak_heap_bytes = h.stats.peak_heap_bytes.max(h.heap_bytes() as u64);
    true
}

/// Large objects of at least this many bytes (prefix included) are mapped
/// directly and unmapped when freed. Through the global allocator
/// (mimalloc) a freed multi-MB buffer stayed resident in its segment cache:
/// array_ops had 93 MB of such anonymous memory at exit next to 97 MB of
/// live large objects (bench/gc/README.md Round 8, `JDRUBY_MEM_STATS`).
/// `JDRUBY_GC_LARGE_MAP_KB` overrides it. Measured (interleaved x7):
/// 256 KiB vs 1 MiB gave string_build -12 MB RSS, hash_ops -12, array_ops
/// -7, binary_trees -6, wall unchanged; 64/32 KiB were worse on array_ops.
/// Default 256 KiB (main's decision; rt14 re-measured -5..-13 MB peak RSS on
/// binary_trees/array_ops/hash_ops/string_build, CPU time within +-2%).
/// gcx5: default 84 KiB (cg31: objects of 84-256 KiB going through mimalloc
/// held ~20 MB retained at the Rails peak; `JDRUBY_GC_LARGE_MAP_KB=256`
/// restores the old threshold). Numbers: bench/gc/README.md round 15.
#[cfg(target_os = "linux")]
fn large_map_min() -> usize {
    static M: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *M.get_or_init(|| crate::env_kib("JDRUBY_GC_LARGE_MAP_KB").unwrap_or(84 << 10))
}

#[cfg(target_os = "linux")]
extern "C" {
    #[link_name = "mmap"]
    fn os_mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    #[link_name = "munmap"]
    fn os_munmap(addr: *mut u8, len: usize) -> i32;
}

#[cfg(target_os = "linux")]
extern "C" {
    #[link_name = "mprotect"]
    fn os_mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
}

#[cfg(target_os = "linux")]
extern "C" {
    #[link_name = "getrlimit"]
    fn os_getrlimit(res: i32, rl: *mut [u64; 2]) -> i32;
}

/// RLIMIT_AS is finite (`JDRUBY_GC_RESERVE_ULIMIT=1` reserves anyway).
#[cfg(target_os = "linux")]
fn as_limited() -> bool {
    if std::env::var("JDRUBY_GC_RESERVE_ULIMIT").as_deref() == Ok("1") {
        return false;
    }
    let mut rl = [0u64; 2];
    // RLIMIT_AS = 9; RLIM_INFINITY = u64::MAX
    unsafe { os_getrlimit(9, &mut rl) == 0 && rl[0] != u64::MAX }
}

/// Reservations refused once (RLIMIT_AS, container limit): stop trying.
static RESERVE_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Reservations made / refused (tests, `JDRUBY_GC_MEMLOG`).
pub(crate) static RESERVE_STATS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Address space for a large object that may grow in place: `total` bytes
/// reserved PROT_NONE (not committed, so it counts neither against
/// `vm.overcommit_memory=2`'s commit limit nor as memory), the first `used`
/// bytes made read-write. Null if the reservation or the commit is refused
/// (RLIMIT_AS / `ulimit -v`, commit limit): the caller maps `used` plainly.
unsafe fn large_map_reserved(total: usize, used: usize) -> *mut u8 {
    #[cfg(target_os = "linux")]
    {
        if RESERVE_REFUSED.load(Ordering::Relaxed) || std::env::var_os("JDRUBY_GC_TEST_REFUSE_RESERVE").is_some() {
            return core::ptr::null_mut();
        }
        // PROT_NONE, MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE
        let p = os_mmap(core::ptr::null_mut(), total, 0, 0x02 | 0x20 | 0x4000, -1, 0);
        if p as isize == -1 {
            RESERVE_REFUSED.store(true, Ordering::Relaxed);
            RESERVE_STATS[1].fetch_add(1, Ordering::Relaxed);
            return core::ptr::null_mut();
        }
        if !large_commit(p as usize, 0, used) {
            os_munmap(p, total);
            RESERVE_STATS[1].fetch_add(1, Ordering::Relaxed);
            return core::ptr::null_mut();
        }
        RESERVE_STATS[0].fetch_add(1, Ordering::Relaxed);
        return p;
    }
    #[allow(unreachable_code)]
    {
        let _ = (total, used);
        core::ptr::null_mut()
    }
}

/// Make bytes `[from, to)` of the reservation at `base` read-write (page
/// rounded; the page holding `from` is already accessible when `from` > 0).
unsafe fn large_commit(base: usize, from: usize, to: usize) -> bool {
    #[cfg(target_os = "linux")]
    {
        let a = (from + 4095) & !4095;
        let e = (to + 4095) & !4095;
        return e <= a || os_mprotect((base + a) as *mut u8, e - a, 3) == 0;
    }
    #[allow(unreachable_code)]
    {
        let _ = (base, from, to);
        true
    }
}

/// Zeroed memory for a large object of `total` bytes (null on failure).
unsafe fn large_map(total: usize) -> *mut u8 {
    #[cfg(target_os = "linux")]
    if total >= large_map_min() {
        // PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS
        let p = os_mmap(core::ptr::null_mut(), total, 3, 0x02 | 0x20 | 0x4000 /* MAP_NORESERVE */, -1, 0);
        return if p as isize == -1 { core::ptr::null_mut() } else { p };
    }
    std::alloc::alloc_zeroed(large_layout(total))
}

unsafe fn large_unmap(base: *mut u8, total: usize) {
    #[cfg(target_os = "linux")]
    if total >= large_map_min() {
        // Unmapping tens of MB takes milliseconds (page freeing, TLB
        // shootdown): never inside a pause. Queued; `drain_unmaps` runs on
        // the allocation slow path before any GC work, outside pauses.
        lock(&UNMAP).push((base as usize, total));
        UNMAP_PENDING.store(true, Ordering::Release);
        return;
    }
    std::alloc::dealloc(base, large_layout(total));
}

/// Mapped large objects freed but not yet unmapped (see `large_unmap`).
static UNMAP: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static UNMAP_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Unmap the queued large objects. Called by a registered mutator thread on
/// its allocation slow path, without the heap lock and inside a blocking
/// region, so a pause requested meanwhile does not wait for the syscalls.
/// Unmap every queued mapping now (allocation failure path: may run inside
/// the heap lock, so no blocking-state transition).
fn unmap_pending_now() {
    #[cfg(target_os = "linux")]
    {
        let v = core::mem::take(&mut *lock(&UNMAP));
        for (b, n) in v {
            unsafe { os_munmap(b as *mut u8, n) };
        }
    }
}

pub fn drain_unmaps(rec: *mut ThreadRec) {
    #[cfg(target_os = "linux")]
    {
        if !UNMAP_PENDING.load(Ordering::Acquire) {
            return;
        }
        let v = {
            UNMAP_PENDING.store(false, Ordering::Release);
            let mut g = lock(&UNMAP);
            if g.is_empty() {
                return;
            }
            core::mem::take(&mut *g)
        };
        unsafe { thread::enter_blocking(rec) };
        for (b, n) in v {
            unsafe { os_munmap(b as *mut u8, n) };
        }
        unsafe { thread::leave_blocking(rec) };
    }
    #[cfg(not(target_os = "linux"))]
    let _ = rec;
}

/// Card size of large objects (bytes of the object per card byte).
pub const CARD_SHIFT: usize = 9;
/// Bytes in front of a large object: one card byte per `1 << CARD_SHIFT`
/// bytes of the object, then the prefix length (u64) right before the
/// header. Layout: `[cards ...][pad][reserve: u64][prefix: u64][object]` (reserve = bytes of address space for the object, `grow_large`).
pub const fn card_prefix(size: usize) -> usize {
    let ncards = size.div_ceil(1 << CARD_SHIFT);
    (ncards + 16 + 15) & !15
}
/// Card byte table of large object `p` (index = (addr - p) >> CARD_SHIFT).
#[inline(always)]
pub unsafe fn cards_of(p: usize) -> *mut u8 {
    (p - *((p - 8) as *const u64) as usize) as *mut u8
}
