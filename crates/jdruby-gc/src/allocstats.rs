//! `JDRUBY_ALLOC_STATS=1` (rt18): allocation statistics printed at exit, by
//! object kind and by allocation site, with how many objects died young.
//!
//! Recorded in `alloc` (every Rust/builtin allocation and every compiled-code
//! allocation that misses its inline TLAB bump). Compiled code's inline bump
//! allocations do not pass through here: they are reported as one
//! unattributed count (`TLAB count - recorded`); `JDRUBY_TIER=0` (interpreter)
//! attributes everything.
//!
//! Site: a key from the runtime hook (`set_site_hook`: innermost Ruby frame's
//! FuncMeta + line, and the builtin method entry when the allocating frame is
//! a builtin), resolved to text at exit (`set_site_namer`). "Died young" =
//! allocated - promoted, where promoted = the object got `GC_MARK` (old) for
//! the first time: an address -> site side table, updated in `mark`.
//! Cost: a lock + two hash-map updates per recorded allocation (diagnostic).
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// The allocator's existing slow path serves statistics and object tracing.
pub static ON: AtomicBool = AtomicBool::new(false);
static SITE_HOOK: AtomicUsize = AtomicUsize::new(0);
static SITE_NAMER: AtomicUsize = AtomicUsize::new(0);

/// Observer of new objects. Only the header has been initialized at this
/// point. The callback must never allocate a GC object or invoke Ruby.
pub type AllocationHook = fn(jdruby_abi::Value);
// Keep the pre-existing statistics setting across tracing sessions.
static OBSERVER: Mutex<Option<(AllocationHook, bool)>> = Mutex::new(None);
pub fn set_allocation_hook(hook: Option<AllocationHook>) {
    let mut slot = OBSERVER.lock().unwrap_or_else(|e| e.into_inner());
    let stats = slot.map_or_else(|| ON.load(Ordering::Relaxed), |(_, stats)| stats);
    *slot = hook.map(|f| (f, stats));
    ON.store(stats || hook.is_some(), Ordering::Release);
}

/// Site key of the current allocation: (frame meta or 0, line, builtin entry or 0).
pub type SiteFn = fn() -> (u64, u32, u64);
/// Text for a site key (called at exit only).
pub type NameFn = fn((u64, u32, u64)) -> String;

pub fn set_site_hook(f: SiteFn) {
    SITE_HOOK.store(f as usize, Ordering::Release);
}
pub fn set_site_namer(f: NameFn) {
    SITE_NAMER.store(f as usize, Ordering::Release);
}

#[derive(Default, Clone, Copy)]
struct Cnt {
    n: u64,
    bytes: u64,
    promoted: u64,
}

#[derive(Default)]
struct St {
    sites: Vec<((u64, u32, u64), Cnt)>,
    site_ix: HashMap<(u64, u32, u64), u32>,
    /// by kind; 32 + sub-kind for `Internal` (flags bits 32..36)
    kinds: Vec<Cnt>,
    /// object address -> (site index, kind)
    live: HashMap<usize, (u32, u8)>,
    recorded: u64,
}
static ST: Mutex<Option<St>> = Mutex::new(None);

fn kind_filter() -> Option<u8> {
    static F: std::sync::OnceLock<Option<u8>> = std::sync::OnceLock::new();
    *F.get_or_init(|| {
        let n = std::env::var("JDRUBY_ALLOC_STATS_KIND").ok()?;
        (0..48usize).find(|&i| kind_name(i) == n).map(|i| i as u8)
    })
}
/// Record one allocation at `p` (header written: kind bits readable).
#[cold]
pub(crate) unsafe fn record(p: *mut jdruby_abi::Header, size: usize) {
    let observer = *OBSERVER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((observe, stats)) = observer {
        observe(jdruby_abi::Value::from_ptr(p));
        if !stats {
            return;
        }
    }
    let hook = SITE_HOOK.load(Ordering::Acquire);
    let key = if hook == 0 { (0, 0, 0) } else { core::mem::transmute::<usize, SiteFn>(hook)() };
    let kind = ((*p).kind_bits() as usize & 31) as u8;
    let kind = if kind == 23 { 32 + (((*p).flags >> 32) & 15) as u8 } else { kind };
    let mut g = ST.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| St { kinds: vec![Cnt::default(); 48], ..St::default() });
    // yj8: JDRUBY_ALLOC_STATS_KIND=<kind name> (e.g. Array, Int/HBUF): the
    // site tables count only that kind (the kind table counts everything)
    if let Some(f) = kind_filter() {
        if f != kind {
            let k = &mut s.kinds[kind as usize];
            k.n += 1;
            k.bytes += size as u64;
            s.recorded += 1;
            return;
        }
    }
    let ix = match s.site_ix.get(&key) {
        Some(&i) => i,
        None => {
            let i = s.sites.len() as u32;
            s.sites.push((key, Cnt::default()));
            s.site_ix.insert(key, i);
            i
        }
    };
    let c = &mut s.sites[ix as usize].1;
    c.n += 1;
    c.bytes += size as u64;
    let k = &mut s.kinds[kind as usize];
    k.n += 1;
    k.bytes += size as u64;
    s.live.insert(p as usize, (ix, kind));
    s.recorded += 1;
}

/// `p` became old (first `GC_MARK`). Called from marking (world stopped).
#[cold]
pub(crate) fn promoted(p: usize) {
    let mut g = ST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.as_mut() {
        if let Some((ix, kind)) = s.live.remove(&p) {
            s.sites[ix as usize].1.promoted += 1;
            s.kinds[kind as usize].promoted += 1;
        }
    }
}

/// Tests: (recorded, promoted) totals for kind bits `kind`, and reset.
#[cfg(test)]
pub(crate) fn take_kind(kind: u8) -> (u64, u64) {
    let mut g = ST.lock().unwrap_or_else(|e| e.into_inner());
    let r = g.as_ref().map_or((0, 0), |s| {
        let k = s.kinds.get((kind & 31) as usize).copied().unwrap_or_default();
        (k.n, k.promoted)
    });
    *g = None;
    r
}

/// jdruby-abi `Kind` order (object.rs).
const KIND_NAMES: [&str; 32] = [
    "Free", "Object", "Class", "Module", "IClass", "String", "Symbol", "Array", "Hash", "Float", "Bignum", "Range", "Proc", "Env", "Regexp",
    "MatchData", "Exception", "Method", "Struct", "Rational", "Complex", "Io", "Data", "Internal", "Binding", "Thread", "Fiber", "Enumerator",
    "Time", "Set", "k30", "k31",
];

/// Name of a `St::kinds` index (`Internal` split by runtime obj.rs `INT_*`).
fn kind_name(i: usize) -> String {
    const SUB: [&str; 10] = ["?", "ME", "CREF", "THROW", "IVBUF", "ABUF", "SBUF", "HBUF", "HIDX", "BTRAW"];
    if i < 32 {
        KIND_NAMES[i].to_string()
    } else {
        format!("Int/{}", SUB.get(i - 32).copied().unwrap_or("sub?"))
    }
}

/// The report (several lines). `total_allocs`: every allocation counted by
/// the TLABs (inline bumps included).
pub fn report(total_allocs: u64, top: usize) -> String {
    let g = ST.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_ref() else { return "JDGC alloc stats: nothing recorded".into() };
    let namer = SITE_NAMER.load(Ordering::Acquire);
    let mut out = String::new();
    let tb: u64 = s.kinds.iter().map(|k| k.bytes).sum();
    out += &format!(
        "JDGC alloc stats: recorded={} bytes={:.1}MB inline_unattributed={} (compiled-code TLAB bumps; JDRUBY_TIER=0 attributes all)\n",
        s.recorded,
        tb as f64 / 1e6,
        total_allocs.saturating_sub(s.recorded)
    );
    out += "JDGC alloc by kind: kind count bytes avg_bytes died_young%\n";
    let mut ks: Vec<(usize, Cnt)> = s.kinds.iter().copied().enumerate().filter(|(_, k)| k.n != 0).collect();
    ks.sort_by(|a, b| b.1.bytes.cmp(&a.1.bytes));
    for (i, k) in ks {
        out += &format!(
            "  {:<10} {:>10} {:>12} {:>7.1} {:>6.1}\n",
            kind_name(i),
            k.n,
            k.bytes,
            k.bytes as f64 / k.n as f64,
            100.0 * (k.n - k.promoted.min(k.n)) as f64 / k.n as f64
        );
    }
    out += &format!("JDGC alloc by site (top {top} by bytes): count bytes died_young% site\n");
    let mut ss: Vec<&((u64, u32, u64), Cnt)> = s.sites.iter().collect();
    ss.sort_by(|a, b| b.1.bytes.cmp(&a.1.bytes));
    let mut ps = ss.clone();
    ps.sort_by(|a, b| b.1.promoted.cmp(&a.1.promoted));
    for (part, list) in [ss, ps].into_iter().enumerate() {
        if part == 1 {
            out += &format!("JDGC alloc by site (top {top} by promoted objects): count bytes died_young% site promoted\n");
        }
        for (key, c) in list.into_iter().take(top) {
            let name = if namer == 0 { format!("{key:?}") } else { unsafe { core::mem::transmute::<usize, NameFn>(namer)(*key) } };
            out += &format!(
                "  {:>10} {:>12} {:>6.1} {} {}\n",
                c.n,
                c.bytes,
                100.0 * (c.n - c.promoted.min(c.n)) as f64 / c.n as f64,
                name,
                c.promoted
            );
        }
    }
    out
}
