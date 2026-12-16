//! yj1: side exits and the per-function exit profile of the baseline tier
//! under `JDRUBY_BBV=1` (default off).
//!
//! Inspired by YJIT's side exits (yjit/src/codegen.rs `gen_exit`,
//! `side_exit`/`counted_exit`) and its guard-failure recompile policy
//! (core.rs version limit `MAX_VERSIONS`): a failed type guard does not run
//! a generic slow path and rejoin (which would destroy what the guard
//! proved); it leaves the compiled code and resumes the same activation in
//! the interpreter at the guarded op (`run(f, code, cx, pc)`). Because
//! nothing rejoins after a guard, later ops of the same straight-line
//! region may rely on the proved types (`baseline.rs` `Ctx`). A site that
//! exits `EXIT_LIMIT` times becomes generic (old slow path) and the
//! function is recompiled; after `MAX_RECOMPILES` all sites are generic.
//!
//! `JDRUBY_BBV_STATS=1` prints counters at exit (like `--yjit-stats`).

use super::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::Mutex;

pub fn on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_BBV").as_deref() == Ok("1"))
}

const EXIT_LIMIT: u32 = 16;
const MAX_RECOMPILES: u32 = 4;

#[derive(Default)]
struct FnProf {
    exits: HashMap<u32, u32>,
    generic: HashSet<u32>,
    all_generic: bool,
    recompiles: u32,
}

static PROFS: OnceLock<Mutex<HashMap<usize, FnProf>>> = OnceLock::new();
fn profs() -> std::sync::MutexGuard<'static, HashMap<usize, FnProf>> {
    PROFS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Compile-time query: emit the generic (rejoining) path at `pc` of `f`.
pub fn generic(f: &IFunc, pc: usize) -> bool {
    match profs().get(&(f as *const IFunc as usize)) {
        Some(p) => p.all_generic || p.generic.contains(&(pc as u32)),
        None => false,
    }
}

// counters (JDRUBY_BBV_STATS)
pub static EXITS_BIN: AtomicU64 = AtomicU64::new(0);
pub static EXITS_LINE: AtomicU64 = AtomicU64::new(0);
pub static EXITS_POLL: AtomicU64 = AtomicU64::new(0);
pub static EXITS_OTHER: AtomicU64 = AtomicU64::new(0);
pub static RECOMPILES: AtomicU64 = AtomicU64::new(0);
pub static GENERIC_SITES: AtomicU64 = AtomicU64::new(0);
pub static GUARDS_EMITTED: AtomicU64 = AtomicU64::new(0);
pub static GUARDS_ELIDED: AtomicU64 = AtomicU64::new(0);
pub static REDEF_ELIDED: AtomicU64 = AtomicU64::new(0);
pub static SIDE_EXIT_SITES: AtomicU64 = AtomicU64::new(0);
pub static IVAR_MISSES: AtomicU64 = AtomicU64::new(0);

pub fn stats_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| {
        let on = std::env::var_os("JDRUBY_BBV_STATS").is_some();
        if on {
            extern "C" {
                fn atexit(f: extern "C" fn()) -> i32;
            }
            unsafe { atexit(dump) };
        }
        on
    })
}

extern "C" fn dump() {
    let (nfn, ns, bytes, mapped) = super::stats();
    let g = |c: &AtomicU64| c.load(Relaxed);
    eprintln!("bbv stats (JDRUBY_BBV={}):", on() as u8);
    eprintln!("  functions compiled   {nfn:>12}");
    eprintln!("  compile time ms      {:>12.2}", ns as f64 / 1e6);
    eprintln!("  code bytes           {bytes:>12}  (mapped {mapped})");
    eprintln!("  bytes per function   {:>12.0}", if nfn > 0 { bytes as f64 / nfn as f64 } else { 0.0 });
    eprintln!("  side-exit sites      {:>12}", g(&SIDE_EXIT_SITES));
    eprintln!("  type guards emitted  {:>12}", g(&GUARDS_EMITTED));
    eprintln!("  type guards elided   {:>12}", g(&GUARDS_ELIDED));
    eprintln!("  redef checks elided  {:>12}", g(&REDEF_ELIDED));
    eprintln!("  side exits: Bin      {:>12}", g(&EXITS_BIN));
    eprintln!("  side exits: Line     {:>12}", g(&EXITS_LINE));
    eprintln!("  side exits: Poll     {:>12}", g(&EXITS_POLL));
    eprintln!("  side exits: other    {:>12}", g(&EXITS_OTHER));
    eprintln!("  re-entries at loops  {:>12}", g(&REENTRIES));
    eprintln!("  ivar chain misses    {:>12}", g(&IVAR_MISSES));
    eprintln!("  sites made generic   {:>12}", g(&GENERIC_SITES));
    eprintln!("  recompiles           {:>12}", g(&RECOMPILES));
}

/// Generated code's side exit at `pc` (the op there has not run): the rest
/// of the activation runs in the interpreter; its result (or UNDEF_EXIT)
/// is the compiled function's result.
pub unsafe extern "C" fn bl_side_exit(cx: *mut Cx, pc: u64) -> u64 {
    let cxr = &mut *cx;
    let f: &'static IFunc = &cxr.m.funcs[cxr.fi];
    let code = f.code();
    let pc = pc as usize;
    if stats_on() {
        match &code.ops[pc] {
            Op::Bin(..) => &EXITS_BIN,
            Op::Line(..) => &EXITS_LINE,
            Op::Poll => &EXITS_POLL,
            _ => &EXITS_OTHER,
        }
        .fetch_add(1, Relaxed);
    }
    let again = {
        let mut ps = profs();
        let p = ps.entry(f as *const IFunc as usize).or_default();
        let n = p.exits.entry(pc as u32).or_insert(0);
        *n += 1;
        if *n == EXIT_LIMIT && !p.all_generic && p.generic.insert(pc as u32) {
            GENERIC_SITES.fetch_add(1, Relaxed);
            p.recompiles += 1;
            if p.recompiles >= MAX_RECOMPILES {
                p.all_generic = true;
            }
            true
        } else {
            false
        }
    };
    if again {
        RECOMPILES.fetch_add(1, Relaxed);
        super::recompile_bbv(f);
    }
    // the interpreter re-enters compiled code at its next loop head
    // (`take_reenter`), like YJIT resuming JIT code at the next block entry
    let prev = REENTER.with(|r| r.replace(cx as usize));
    let v = run(f, code, cxr, pc).0;
    REENTER.with(|r| r.set(prev));
    v
}

thread_local! {
    static REENTER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
pub static REENTRIES: AtomicU64 = AtomicU64::new(0);

/// See `baseline::reenter`.
#[inline]
pub fn take_reenter(cx: &Cx) -> bool {
    REENTER.with(|r| {
        if r.get() == cx as *const Cx as usize && r.get() != 0 {
            r.set(0);
            REENTRIES.fetch_add(1, Relaxed);
            true
        } else {
            false
        }
    })
}
