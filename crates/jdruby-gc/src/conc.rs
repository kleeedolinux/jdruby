//! Concurrent marking of full cycles (ADR 0004; `JDRUBY_GC_CONCURRENT=1`).
//!
//! The incremental cycle of collect.rs stays as it is (Clearing slices, a
//! Marking state, termination with bounded attempts, `cycle_finish`); what
//! changes is who drains the grey objects between the slices. With the
//! switch on, a slice (`cycle_step`) no longer traces the grey stack in
//! mutator time: it takes the barrier buffers, traces only what may not be
//! traced concurrently (see `collect::conc_safe`), and hands the rest to the
//! marker threads here, which trace while the mutators run. When the
//! markers run out of work (`IDLE`) the next allocation slow path runs a
//! slice again, which is then mostly a termination attempt (stacks, root
//! providers, remembered sets, drained in the pause). A runaway mutator
//! (allocating much faster than the markers trace) gets the old
//! mutator-time slices back (`ASSIST`).
//!
//! Marks: markers set `GC_MARK` with an atomic OR on the header's GC byte
//! (byte 1) and the mark bitmap bit with an atomic OR on its word, so a
//! mutator's atomic header update (remembered-set bits) never loses a mark
//! and a mark never loses one of the mutator's bits. (Mutator code that
//! updates `FL_*`/kind bits with a plain read-modify-write of the whole
//! word can still drop a concurrent mark: see the ADR, "header writes".)
//!
//! Store/mark ordering: the barrier is "store the field, then read the
//! holder's `GC_MARK`" without a fence, so a mutator store still in its
//! store buffer may not be seen by a marker that marked the holder an
//! instant before and reads the field right after. A marker therefore
//! never traces an object marked since its last process-wide memory
//! barrier (`fence`: `membarrier(MEMBARRIER_CMD_PRIVATE_EXPEDITED)`,
//! fallback: an `mprotect` TLB shootdown): newly marked objects wait in a
//! "fresh" list until the next fence; objects handed over by a pause are
//! ready at once (the pause was a handshake).
use crate::lock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

pub(crate) struct Queue {
    pub stack: Vec<usize>,
    pub ranges: Vec<(usize, usize)>,
    /// grey objects only a pause may trace (`collect::conc_safe`)
    pub stw: Vec<usize>,
    /// objects traced by markers since the last `take`
    pub marked: u64,
    /// markers inside `collect::conc_mark`
    pub busy: usize,
    /// a pause owns the work: markers must not start
    pub pause: bool,
    /// a cycle handed work to the markers and has not finished
    pub active: bool,
    /// clearing phase handed to the markers: blocks and large objects whose
    /// marks are still to drop (`collect::conc_clear`)
    pub clear: Vec<usize>,
    pub clear_large: Vec<usize>,
    /// objects allocated during the marking phase that a marker reached:
    /// marked (and traced) by the next pause, never by a marker
    pub fresh: Vec<usize>,
}

pub(crate) static Q: Mutex<Queue> = Mutex::new(Queue { stack: Vec::new(), ranges: Vec::new(), stw: Vec::new(), marked: 0, busy: 0, pause: false, active: false, clear: Vec::new(), clear_large: Vec::new(), fresh: Vec::new() });

/// Allocation since the start of concurrent marking is "fresh": a marker
/// must not mark or trace such an object (it may still be uninitialised, or
/// be reached only through a stale word: a slot beyond an Array's length,
/// a card's dead slot, that held a dead object at the same address). Block
/// allocation tags the lines it hands to a TLAB (`heap::LM_FRESH` line
/// mark; the sweep recomputes line marks), large allocation records the
/// object here. Set at the marking-start pause, cleared at `cycle_finish`.
pub(crate) static FRESH: AtomicBool = AtomicBool::new(false);
pub(crate) static FRESH_LARGE: Mutex<Option<std::collections::HashSet<usize>>> = Mutex::new(None);
pub(crate) fn fresh_large_add(p: usize) {
    lock(&FRESH_LARGE).get_or_insert_with(Default::default).insert(p);
}
pub(crate) fn is_fresh_large(p: usize) -> bool {
    lock(&FRESH_LARGE).as_ref().is_some_and(|s| s.contains(&p))
}
pub(crate) fn fresh_end() {
    FRESH.store(false, Ordering::SeqCst);
    *lock(&FRESH_LARGE) = None;
}
/// Pause side, after `take`: the fresh objects markers reached.
pub(crate) fn take_fresh() -> Vec<usize> {
    core::mem::take(&mut lock(&Q).fresh)
}

impl Queue {
    fn has_work(&self) -> bool {
        !self.stack.is_empty() || !self.ranges.is_empty() || !self.clear.is_empty() || !self.clear_large.is_empty()
    }
}

/// Pause side: stop the markers and take the unfinished clearing work back
/// (empty when the markers finished it).
pub(crate) fn take_clear() -> (Vec<usize>, Vec<usize>) {
    let mut g = lock(&Q);
    if g.clear.is_empty() && g.clear_large.is_empty() && g.busy == 0 {
        return (Vec::new(), Vec::new());
    }
    g.pause = true;
    STOP.store(true, Ordering::SeqCst);
    while g.busy > 0 {
        g = DONE_CV.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    STOP.store(false, Ordering::SeqCst);
    g.pause = false;
    let r = (core::mem::take(&mut g.clear), core::mem::take(&mut g.clear_large));
    IDLE.store(!g.has_work(), Ordering::Release);
    r
}

/// Pause side: hand the clearing phase (blocks, large objects) to the markers.
pub(crate) fn give_clear(blocks: Vec<usize>, large: Vec<usize>) {
    ensure_started();
    let mut g = lock(&Q);
    g.clear.extend(blocks);
    g.clear_large.extend(large);
    g.pause = false;
    g.active = true;
    IDLE.store(!g.has_work(), Ordering::Release);
    HANDOVERS.fetch_add(1, Ordering::Relaxed);
    drop(g);
    WORK_CV.notify_all();
}
static WORK_CV: Condvar = Condvar::new();
static DONE_CV: Condvar = Condvar::new();
/// Running markers return their work as soon as they see it.
pub(crate) static STOP: AtomicBool = AtomicBool::new(false);
/// Markers have nothing left to trace (a slice should run).
pub(crate) static IDLE: AtomicBool = AtomicBool::new(true);
/// The current slice drains in mutator time (runaway allocation).
pub(crate) static ASSIST: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicUsize = AtomicUsize::new(0);
static CHILD: AtomicBool = AtomicBool::new(false);
static FORKING: AtomicBool = AtomicBool::new(false);

/// Diagnostics: marker nanoseconds (wall, inside `conc_mark`), objects
/// traced by markers, fences, handovers, cycles finished concurrently.
pub static MARK_NS: AtomicU64 = AtomicU64::new(0);
/// marker nanoseconds spent in the clearing phase
pub static CLEAR_NS: AtomicU64 = AtomicU64::new(0);
pub static MARKED: AtomicU64 = AtomicU64::new(0);
pub static FENCES: AtomicU64 = AtomicU64::new(0);
pub static HANDOVERS: AtomicU64 = AtomicU64::new(0);
pub static CYCLES: AtomicU64 = AtomicU64::new(0);
pub static DEFERRED: AtomicU64 = AtomicU64::new(0);
/// references to fresh objects left to a pause
pub static FRESH_REFS: AtomicU64 = AtomicU64::new(0);
/// Slices that drained in mutator time because the mutator ran away.
pub static ASSISTS: AtomicU64 = AtomicU64::new(0);
pub static FINISHED_IN_PAUSE: AtomicU64 = AtomicU64::new(0);

/// Census line.
pub(crate) fn census_line() -> String {
    if !on() && HANDOVERS.load(Ordering::Relaxed) == 0 {
        return String::new();
    }
    let l = |a: &AtomicU64| a.load(Ordering::Relaxed);
    format!(
        "JDGC concurrent markers={} cycles={} marker_ms={:.1} clear_ms={:.1} traced={} fences={} handovers={} deferred={} fresh_refs={} assists={} finished_in_pause={} membarrier={} index_waits={} index_wait_ms={:.1}\n",
        STARTED.load(Ordering::Relaxed),
        l(&CYCLES),
        l(&MARK_NS) as f64 / 1e6,
        l(&CLEAR_NS) as f64 / 1e6,
        l(&MARKED),
        l(&FENCES),
        l(&HANDOVERS),
        l(&DEFERRED),
        l(&FRESH_REFS),
        l(&ASSISTS),
        l(&FINISHED_IN_PAUSE),
        MB_OK.load(Ordering::Relaxed),
        l(&crate::heap::INDEX_WAITS),
        l(&crate::heap::INDEX_WAIT_NS) as f64 / 1e6
    )
}

fn env_on(name: &str) -> bool {
    std::env::var(name).as_deref() == Ok("1")
}

/// `JDRUBY_GC_CONCURRENT=1` (and not in a forked child, which has no
/// marker threads: it finishes a cycle in slices).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let want = match FORCE.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => *ON.get_or_init(|| env_on("JDRUBY_GC_CONCURRENT")),
    };
    want && !CHILD.load(Ordering::Relaxed) && !FENCE_FAILED.load(Ordering::Acquire)
}
/// Tests: 1 = on, 2 = off, 0 = from the environment.
pub(crate) static FORCE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// `JDRUBY_GC_CONC_STRESS=1`: markers yield / sleep at random points.
pub(crate) fn stress() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    STRESS_FORCE.load(Ordering::Relaxed) || *ON.get_or_init(|| env_on("JDRUBY_GC_CONC_STRESS"))
}
/// Clearing phase by the markers too (`JDRUBY_GC_CONC_CLEAR=1`; default
/// off: with it, alloc_churn under GC_STRESS + CONC_STRESS + VERIFY loses
/// header marks in tiers 1/2, cause not found yet; see the ADR).
pub(crate) fn clear_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_CONC_CLEAR").as_deref() == Ok("1"))
}
/// Big barrier deltas handed to the markers without draining
/// (`JDRUBY_GC_CONC_DELTA=1`; default off: the slice drains the delta as
/// far as its budget goes, the rest goes to the markers. With it on,
/// alloc_churn under GC_STRESS + CONC_STRESS + VERIFY failed 4 of 24
/// runs, cause not found yet; see the ADR).
pub(crate) fn delta_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_GC_CONC_DELTA").as_deref() == Ok("1"))
}
/// Tests: stress mode on.
pub(crate) static STRESS_FORCE: AtomicBool = AtomicBool::new(false);

/// Number of marker threads (`JDRUBY_GC_MARKERS`, default 1, at most 8).
fn markers() -> usize {
    std::env::var("JDRUBY_GC_MARKERS").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).clamp(1, 8)
}

/// Start the marker threads (once).
pub(crate) fn ensure_started() {
    if STARTED.load(Ordering::Acquire) != 0 {
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // (membarrier registration can take ~10 ms: done by the marker
        // thread itself, not in the pause that starts it)
        #[cfg(unix)]
        register_fork_handlers();
        let n = markers();
        for i in 0..n {
            let _ = std::thread::Builder::new().name(format!("jdgc-mark-{i}")).spawn(marker_loop);
        }
        STARTED.store(n, Ordering::Release);
    });
}

/// Markers hold work (a slice would only take it back).
pub(crate) fn working() -> bool {
    on() && !IDLE.load(Ordering::Acquire)
}

/// Pause side (world stopped): stop the markers and take every queued item.
/// Returns (grey, ranges, pause-only grey, objects traced by markers).
pub(crate) fn take() -> (Vec<usize>, Vec<(usize, usize)>, Vec<usize>, u64) {
    let mut g = lock(&Q);
    if !g.active && g.stack.is_empty() && g.ranges.is_empty() && g.stw.is_empty() {
        let m = core::mem::take(&mut g.marked);
        return (Vec::new(), Vec::new(), Vec::new(), m);
    }
    g.pause = true;
    STOP.store(true, Ordering::SeqCst);
    while g.busy > 0 {
        g = DONE_CV.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    STOP.store(false, Ordering::SeqCst);
    // nothing queued any more: until the pause gives work back, the next
    // slow path may run a slice
    IDLE.store(g.clear.is_empty() && g.clear_large.is_empty(), Ordering::Release);
    let m = core::mem::take(&mut g.marked);
    (core::mem::take(&mut g.stack), core::mem::take(&mut g.ranges), core::mem::take(&mut g.stw), m)
}

/// Pause side: hand grey work to the markers (they start after the pause).
pub(crate) fn give(stack: Vec<usize>, ranges: Vec<(usize, usize)>, stw: Vec<usize>) {
    ensure_started();
    let mut g = lock(&Q);
    g.stack.extend(stack);
    g.ranges.extend(ranges);
    g.stw.extend(stw);
    g.pause = false;
    g.active = true;
    IDLE.store(!g.has_work(), Ordering::Release);
    HANDOVERS.fetch_add(1, Ordering::Relaxed);
    drop(g);
    WORK_CV.notify_all();
}

/// The cycle's marking is complete (pause side, after `take`).
pub(crate) fn finish(concurrent: bool) {
    let mut g = lock(&Q);
    if g.active {
        CYCLES.fetch_add(1, Ordering::Relaxed);
        if !concurrent {
            // the terminating slice drained in mutator time (assist / sync)
            FINISHED_IN_PAUSE.fetch_add(1, Ordering::Relaxed);
        }
    }
    g.active = false;
    g.pause = false;
    g.stack.clear();
    g.ranges.clear();
    g.stw.clear();
    g.clear.clear();
    g.clear_large.clear();
    g.fresh.clear();
    IDLE.store(true, Ordering::Release);
}

fn marker_loop() {
    #[cfg(target_os = "linux")]
    static FENCE_INIT: std::sync::Once = std::sync::Once::new();
    #[cfg(target_os = "linux")]
    FENCE_INIT.call_once(fence_init);
    let mut rng = 0x9e37_79b9_7f4a_7c15u64 ^ (std::thread::current().id().as_u64_hash());
    loop {
        let (stack, ranges) = {
            let mut g = lock(&Q);
            loop {
                // Checked under the queue lock before claiming work:
                // unfenced entries returned by any marker must be
                // drained by the next stop-the-world pause.
                if FENCE_FAILED.load(Ordering::Acquire) {
                    return;
                }
                if g.active && !g.pause && !FORKING.load(Ordering::SeqCst) && g.has_work() {
                    break;
                }
                g = WORK_CV.wait(g).unwrap_or_else(|e| e.into_inner());
            }
            let n = STARTED.load(Ordering::Relaxed).max(1);
            if !g.clear.is_empty() || !g.clear_large.is_empty() {
                // clearing phase: a share of the blocks and large objects
                let k = (g.clear.len() / n).max(64).min(g.clear.len());
                let at = g.clear.len() - k;
                let c = g.clear.split_off(at);
                let kl = (g.clear_large.len() / n).max(16).min(g.clear_large.len());
                let at = g.clear_large.len() - kl;
                let cl = g.clear_large.split_off(at);
                g.busy += 1;
                drop(g);
                let t = std::time::Instant::now();
                let (c, cl) = unsafe { crate::collect::conc_clear(c, cl) };
                CLEAR_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                let mut g = lock(&Q);
                g.clear.extend(c);
                g.clear_large.extend(cl);
                g.busy -= 1;
                let more = g.has_work();
                if g.busy == 0 {
                    if !more && g.active {
                        IDLE.store(true, Ordering::Release);
                    }
                    DONE_CV.notify_all();
                }
                if more {
                    WORK_CV.notify_all();
                }
                continue;
            }
            let stack = if n == 1 {
                core::mem::take(&mut g.stack)
            } else {
                let k = (g.stack.len() / n).max(256).min(g.stack.len());
                let at = g.stack.len() - k;
                g.stack.split_off(at)
            };
            let ranges = if n == 1 || stack.is_empty() {
                if n == 1 {
                    core::mem::take(&mut g.ranges)
                } else {
                    g.ranges.pop().into_iter().collect()
                }
            } else {
                Vec::new()
            };
            g.busy += 1;
            (stack, ranges)
        };
        let t = std::time::Instant::now();
        let (s, r, d, n, fr) = unsafe { crate::collect::conc_mark(stack, ranges, &mut rng) };
        MARK_NS.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        MARKED.fetch_add(n, Ordering::Relaxed);
        DEFERRED.fetch_add(d.len() as u64, Ordering::Relaxed);
        FRESH_REFS.fetch_add(fr.len() as u64, Ordering::Relaxed);
        let mut g = lock(&Q);
        g.fresh.extend(fr);
        g.stack.extend(s);
        g.ranges.extend(r);
        g.stw.extend(d);
        g.marked += n;
        g.busy -= 1;
        let empty = !g.has_work();
        if g.busy == 0 {
            if empty && g.active {
                IDLE.store(true, Ordering::Release);
            }
            DONE_CV.notify_all();
        }
        if !empty {
            WORK_CV.notify_all();
        }
    }
}

trait IdHash {
    fn as_u64_hash(&self) -> u64;
}
impl IdHash for std::thread::ThreadId {
    fn as_u64_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
}

/// xorshift step for the stress mode.
#[inline]
pub(crate) fn rand(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

/// Stress mode: sometimes yield, sometimes sleep up to 200 us.
pub(crate) fn stress_point(s: &mut u64) {
    let r = rand(s);
    match r % 64 {
        0 => std::thread::sleep(std::time::Duration::from_micros(r >> 58 << 2)),
        1..=4 => std::thread::yield_now(),
        _ => {}
    }
}

// ---- process-wide memory barrier ----------------------------------------

static MB_OK: AtomicBool = AtomicBool::new(false);
static FENCE_FAILED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
extern "C" {
    fn syscall(n: i64, ...) -> i64;
    fn mprotect(addr: *mut u8, len: usize, prot: i32) -> i32;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const SYS_MEMBARRIER: i64 = 324;
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const SYS_MEMBARRIER: i64 = 283;
#[cfg(all(target_os = "linux", not(any(target_arch = "x86_64", target_arch = "aarch64"))))]
const SYS_MEMBARRIER: i64 = -1;
#[cfg(target_os = "linux")]
const MB_PRIVATE_EXPEDITED: i64 = 1 << 3;
#[cfg(target_os = "linux")]
const MB_REGISTER_PRIVATE_EXPEDITED: i64 = 1 << 4;
#[cfg(target_os = "linux")]
static PAGE: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "linux")]
static PAGE_LOCK: Mutex<()> = Mutex::new(());

#[cfg(target_os = "linux")]
fn fence_init() {
    unsafe {
        if SYS_MEMBARRIER > 0 && std::env::var("JDRUBY_GC_MEMBARRIER").as_deref() != Ok("0") && syscall(SYS_MEMBARRIER, MB_REGISTER_PRIVATE_EXPEDITED, 0i64, 0i64) == 0 {
            MB_OK.store(true, Ordering::Release);
            return;
        }
        // PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS
        let p = mmap(core::ptr::null_mut(), 4096, 3, 0x02 | 0x20, -1, 0);
        if p as isize != -1 {
            PAGE.store(p as usize, Ordering::Release);
        }
    }
}

/// Success guarantees every mutator's earlier stores are visible to the
/// caller. Sleeping for a fixed duration cannot establish this ordering.
/// If the OS cannot provide a barrier, permanently fall back to slices.
pub(crate) fn fence() -> bool {
    if FENCE_FAILED.load(Ordering::Acquire) {
        return false;
    }
    FENCES.fetch_add(1, Ordering::Relaxed);
    #[cfg(test)]
    let fail = std::env::var_os("JDGC_TEST_FAIL_FENCE").is_some();
    #[cfg(not(test))]
    let fail = false;
    if !fail && process_barrier() {
        return true;
    }
    FENCE_FAILED.store(true, Ordering::Release);
    false
}

#[cfg(windows)]
fn process_barrier() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn FlushProcessWriteBuffers();
    }
    unsafe { FlushProcessWriteBuffers() };
    true
}

#[cfg(not(any(windows, target_os = "linux")))]
fn process_barrier() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn process_barrier() -> bool {
    unsafe {
        if MB_OK.load(Ordering::Acquire) && syscall(SYS_MEMBARRIER, MB_PRIVATE_EXPEDITED, 0i64, 0i64) == 0 {
            return true;
        }
        let _g = lock(&PAGE_LOCK);
        let p = PAGE.load(Ordering::Acquire) as *mut u8;
        if p.is_null() {
            return false;
        }
        // FlushProcessWriteBuffers: downgrading a dirty, resident page makes
        // the kernel shoot down its TLB entry on every CPU running a thread
        // of this process (an IPI, which serialises those CPUs).
        core::ptr::write_volatile(p, 1);
        if mprotect(p, 4096, 1) != 0 || mprotect(p, 4096, 3) != 0 {
            // Another marker could already be waiting on PAGE_LOCK.
            // Never write to the page again if it may be read-only.
            PAGE.store(0, Ordering::Release);
            return false;
        }
    }
    core::sync::atomic::fence(Ordering::SeqCst);
    true
}

// ---- fork ------------------------------------------------------------------

#[cfg(unix)]
extern "C" fn fork_prepare() {
    FORKING.store(true, Ordering::SeqCst);
    let mut g = lock(&Q);
    STOP.store(true, Ordering::SeqCst);
    while g.busy > 0 {
        g = DONE_CV.wait(g).unwrap_or_else(|e| e.into_inner());
    }
    STOP.store(false, Ordering::SeqCst);
}
#[cfg(unix)]
extern "C" fn fork_parent() {
    FORKING.store(false, Ordering::SeqCst);
    WORK_CV.notify_all();
}
#[cfg(unix)]
extern "C" fn fork_child() {
    // no marker threads here: the queued work stays and the cycle finishes
    // in slices (`on()` is false, `take` still returns the queue)
    CHILD.store(true, Ordering::SeqCst);
    FORKING.store(false, Ordering::SeqCst);
    STARTED.store(0, Ordering::SeqCst);
    if let Ok(mut g) = Q.try_lock() {
        g.busy = 0;
    }
    IDLE.store(true, Ordering::SeqCst);
}
#[cfg(unix)]
fn register_fork_handlers() {
    extern "C" {
        fn pthread_atfork(p: Option<extern "C" fn()>, a: Option<extern "C" fn()>, c: Option<extern "C" fn()>) -> i32;
    }
    unsafe { pthread_atfork(Some(fork_prepare), Some(fork_parent), Some(fork_child)) };
}
