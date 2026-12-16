//! cpx: call-path switches and counters (docs/adr/0008).
//!
//! `JDRUBY_CPX_STATS=<file>` (stats builds only, see `BUILT`): counts the call-path events below and rewrites
//! `<file>` every 2 s and at exit (one `name value` line each); off = one
//! predictable branch per event. `bench/cpx_fixed.sh` reads it per request.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

macro_rules! counters {
    ($($name:ident),* $(,)?) => {
        #[allow(non_camel_case_types, dead_code)]
        #[derive(Clone, Copy)]
        #[repr(usize)]
        pub enum C { $($name),*, _N }
        const NAMES: &[&str] = &[$(stringify!($name)),*];
    };
}
counters! {
    send_plain_heap, send_plain_imm, send_kw, send_splat, send_blockpass, send_kw_splat, send_kw_blockpass, send_other_flags,
    dispatch_hit, dispatch_miss, dispatch_nocache, dispatch_refined,
    bp_nil, bp_proc, bp_symbol, bp_other,
    invoke_compiled, invoke_builtin, invoke_attr, invoke_bmethod, invoke_kw,
    builtin_fast, builtin_fast_fallback, builtin_tramp,
    super_plain, super_flagged, super_cache_hit, super_cache_miss, super_refined,
    yield_plain, yield_flagged, call_proc, call_proc_native,
    bind_fast, bind_kw_passed, bind_kw_accept_nokw, bind_rest, bind_post, bind_autosplat, bind_other,
    kw_callee_compiled_named, kw_callee_compiled_rest, kw_callee_compiled_nokw, kw_callee_builtin, kw_callee_other,
    kw_hash_len_1, kw_hash_len_2, kw_hash_len_3, kw_hash_len_more,
    stack_proc_made, heap_proc_made, rust_call, rust_call_cached,
    gmc_hit, gmc_miss, pc_hit, pc_miss, builtin_leaf,
}

/// The counters exist only in builds made with `JDRUBY_CPX_STATS_BUILD=1 cargo build`
/// (a normal build compiles every `bump` away: ~100k events per Rails request).
const BUILT: bool = option_env!("JDRUBY_CPX_STATS_BUILD").is_some();
static ON: AtomicBool = AtomicBool::new(false);
static CNT: [AtomicU64; C::_N as usize] = [const { AtomicU64::new(0) }; C::_N as usize];

/// Counts event `c` when `JDRUBY_CPX_STATS` is set.
#[inline(always)]
pub fn bump(c: C) {
    if BUILT && ON.load(Relaxed) {
        CNT[c as usize].fetch_add(1, Relaxed);
    }
}
#[inline(always)]
pub fn stats_on() -> bool {
    BUILT && ON.load(Relaxed)
}

/// Stats builds: calls per builtin method entry (fast tramp + invoke), written
/// to `<file>.builtins` as `count Class#name` lines, most called first.
static BCALLS: std::sync::Mutex<Option<std::collections::HashMap<usize, (u64, String)>>> = std::sync::Mutex::new(None);
#[cold]
#[inline(never)]
pub fn bcall(me: crate::Value) {
    let mut g = BCALLS.lock().unwrap_or_else(|e| e.into_inner());
    let e = g.get_or_insert_with(Default::default).entry(me.0 as usize).or_insert_with(|| {
        let m = crate::rme(me);
        (0, format!("{}#{}", crate::class_name(m.owner), crate::sym_str(m.name)))
    });
    e.0 += 1;
}
fn dump_builtins(path: &str) {
    let mut by: std::collections::HashMap<String, u64> = Default::default();
    if let Some(h) = BCALLS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        for (n, name) in h.values() {
            *by.entry(name.clone()).or_insert(0) += n;
        }
    }
    let mut v: Vec<(u64, String)> = by.into_iter().map(|(a, b)| (b, a)).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    let s: String = v.iter().take(300).map(|(n, name)| format!("{n} {name}\n")).collect();
    let _ = std::fs::write(format!("{path}.builtins"), s);
}

fn dump(path: &str) {
    if BUILT {
        dump_builtins(path);
    }
    let mut s = String::new();
    for (i, n) in NAMES.iter().enumerate() {
        s.push_str(&format!("{n} {}\n", CNT[i].load(Relaxed)));
    }
    s.push_str(&format!("stack_proc_made_total {}\n", crate::call::STACK_MADE.load(Relaxed)));
    // GC totals (these lines exist in every build)
    let g = jdruby_gc::stats();
    s.push_str(&format!(
        "gc_young {}\ngc_young_slices {}\ngc_full {}\ngc_alloc_objects {}\ngc_alloc_kbytes {}\ngc_pause_us {}\n",
        g.young_collections,
        g.young_slices,
        g.full_collections,
        g.allocated_objects,
        g.allocated_bytes / 1024,
        g.total_pause_ns / 1000
    ));
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, s).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

// ---- the executable's text on 2 MB pages --------------------------------------
// Measured on the Rails benchmark (perf, iTLB-load-misses:u): 60% of the
// instruction-TLB misses are in the binary's own 8 MB of text (4 KiB file pages;
// the kernel has no file THP). A process that has installed `JDRUBY_HUGE_TEXT`
// (default 64, 0 = never) tier-2 functions is long running: it then copies the
// 2 MB-aligned interior of its text mapping to anonymous memory with
// MADV_HUGEPAGE and moves that over the original addresses with one mremap (same
// bytes at the same addresses; atomic for the other threads). Short scripts never
// pay the copy. Off under JDRUBY_PERFMAP (perf resolves symbols through the file
// mapping). Fails silently (no THP, execmem denied): the file mapping stays.
static T2_INSTALLED: AtomicU64 = AtomicU64::new(0);
static HUGE_AFTER: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
/// Called by the interpreter for every installed tier-2 function.
#[inline]
pub fn tier2_installed() {
    let n = T2_INSTALLED.fetch_add(1, Relaxed) + 1;
    if n == *HUGE_AFTER.get_or_init(|| {
        if std::env::var_os("JDRUBY_PERFMAP").is_some() {
            return 0;
        }
        std::env::var("JDRUBY_HUGE_TEXT").ok().and_then(|s| s.parse().ok()).unwrap_or(64)
    }) {
        huge_text();
    }
}
/// Bytes of text moved to 2 MB pages (0 = not done), for tests and reports.
pub static HUGE_TEXT_BYTES: AtomicU64 = AtomicU64::new(0);
#[cold]
#[inline(never)]
fn huge_text() {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    unsafe {
        use std::ffi::c_void;
        extern "C" {
            fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
            fn munmap(addr: *mut c_void, len: usize) -> i32;
            fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
            fn madvise(addr: *mut c_void, len: usize, advice: i32) -> i32;
            fn mremap(old: *mut c_void, old_len: usize, new_len: usize, flags: i32, new: *mut c_void) -> *mut c_void;
        }
        const H: usize = 2 << 20;
        const FAILED: *mut c_void = usize::MAX as *mut c_void;
        let me = huge_text as usize;
        let Ok(maps) = std::fs::read_to_string("/proc/self/maps") else { return };
        let mut range = None;
        for l in maps.lines() {
            let mut it = l.split_whitespace();
            let (Some(r), Some(p)) = (it.next(), it.next()) else { continue };
            let Some((a, b)) = r.split_once('-') else { continue };
            let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else { continue };
            if a <= me && me < b {
                if p == "r-xp" {
                    range = Some((a, b));
                }
                break;
            }
        }
        let Some((a, b)) = range else { return };
        let (s, e) = ((a + H - 1) & !(H - 1), b & !(H - 1));
        if e <= s {
            return;
        }
        let len = e - s;
        // PROT_READ|PROT_WRITE = 3, MAP_PRIVATE|MAP_ANONYMOUS = 0x22
        let raw = mmap(std::ptr::null_mut(), len + H, 3, 0x22, -1, 0);
        if raw == FAILED {
            return;
        }
        let t = (raw as usize + H - 1) & !(H - 1);
        madvise(t as *mut c_void, len, 14); // MADV_HUGEPAGE
        std::ptr::copy_nonoverlapping(s as *const u8, t as *mut u8, len);
        // PROT_READ|PROT_EXEC = 5; MREMAP_MAYMOVE|MREMAP_FIXED = 3
        if mprotect(t as *mut c_void, len, 5) != 0 || mremap(t as *mut c_void, len, len, 3, s as *mut c_void) == FAILED {
            munmap(raw, len + H);
            return;
        }
        // the slack before and after the moved part
        if t > raw as usize {
            munmap(raw, t - raw as usize);
        }
        let tail = raw as usize + len + H - (t + len);
        if tail > 0 {
            munmap((t + len) as *mut c_void, tail);
        }
        HUGE_TEXT_BYTES.store(len as u64, Relaxed);
    }
}

/// Called once at VM start.
pub fn init() {
    let Some(path) = std::env::var_os("JDRUBY_CPX_STATS").and_then(|p| p.into_string().ok()).filter(|p| !p.is_empty()) else { return };
    ON.store(true, Relaxed);
    let _ = std::thread::Builder::new().name("jdruby-cpxstat".into()).spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        dump(&path);
    });
}
