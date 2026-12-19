//! Tier 0 (ADR-0002): a direct interpreter over the JDRuby HIR.
//!
//! It executes the same `jdruby_ir::Program` the LLVM back end consumes and
//! follows the same ABI (`jdruby_abi`): every interpreted function is entered
//! through one generic `JdFn` trampoline (`tramp`), whose identity is found
//! from `data` (method entry -> `RMe.meta`, Proc -> `RProc.meta`, cref of a
//! class body / top level -> the thread-local `NEXT`). Each function's
//! `FuncMeta` is the first field of its `IFunc` record, so the meta address the
//! runtime stores is the record address. Frames are real `Frame`s linked like
//! compiled code links them; registers are a native-stack array (seen by the
//! conservative GC scan); env slots as in compiled code.
//!
//! The semantics of every instruction mirror `jdruby-codegen/src/emit.rs`
//! (the executable specification): same runtime entry points, same flags,
//! same inline fast paths (fixnum/flonum arithmetic behind the redefinition
//! flags, slot-cached ivars, const cache, call-cache direct calls).
//!
//! Promotion: a call counter per function and a back-edge counter per
//! function; on the first threshold crossing the function (and its blocks) is
//! compiled by the existing LLVM pipeline through the driver's hooks, using
//! the interpreter's metas, and later entries forward to the compiled code.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

mod baseline;
pub mod coverage;
mod ic_const;

use jdruby_abi::*;
use jdruby_ir::{BlockArg, ConstBase, DefinedKind, FuncKind, Inst, Program, Reg, Special, Term, ThrowKind};
use jdruby_runtime as rt;
use std::cell::{Cell, UnsafeCell};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;

const MAGIC: u32 = 0x4a44_5449; // cg31: u32 (was u64), packed with the counters
const PROC_ENV_OFF: usize = std::mem::offset_of!(rt::RProc, env);
const PROC_META_OFF: usize = std::mem::offset_of!(rt::RProc, meta);
const NIL: Value = Value::NIL;
const NOH: u32 = u32::MAX;

// ---------------------------------------------------------------------------
// configuration

/// 0 = interpreter only, 1 = tiered (default: interpret, compile hot code),
/// 2 = compile up front, retaining the HIR for calls observed by a TracePoint.
pub fn tier() -> u32 {
    static T: OnceLock<u32> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_TIER").ok().and_then(|v| v.parse().ok()).unwrap_or(1))
}
static TIER_OVERRIDE: AtomicU32 = AtomicU32::new(u32::MAX);
/// The CLI's `--interp` / `--jit=...` switches.
pub fn set_tier(t: u32) {
    TIER_OVERRIDE.store(t, Relaxed);
}
fn cur_tier() -> u32 {
    match TIER_OVERRIDE.load(Relaxed) {
        u32::MAX => tier(),
        t => t,
    }
}
/// yj2: TracePoint events the runtime fires for every tier (raise: exc.rs,
/// thread begin/end, script_compiled). A TracePoint enabled only for those
/// (Rails dev: a permanent `:raise` hook) must not keep the process in the
/// interpreter: before this, every call went through `tramp` and nothing was
/// promoted after boot. `JDRUBY_TRACE_NEUTRAL=0` restores the old behaviour.
pub(crate) fn trace_code_events() -> u32 {
    use rt::trace_ev::*;
    static M: OnceLock<u32> = OnceLock::new();
    *M.get_or_init(|| if std::env::var("JDRUBY_TRACE_NEUTRAL").is_ok_and(|v| v == "0") { u32::MAX } else { !(RAISE | THREAD_BEGIN | THREAD_END | SCRIPT_COMPILED) })
}
#[inline]
fn tracing_code() -> bool {
    rt::TRACE_MASK.load(Relaxed) & trace_code_events() != 0
}
fn env_u32(k: &str, d: u32) -> u32 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}
/// Calls before a function is compiled (`JDRUBY_JIT_CALLS`). 10000 since the
/// baseline tier runs warm code (cg16, measured): Rails smoke 131 -> 16 LLVM
/// promotions, peak RSS 359 -> 250 MB, same wall; no bench/ program slower
/// (all are hot enough to promote anyway). Was 200 / 2000.
fn call_threshold() -> u32 {
    static T: OnceLock<u32> = OnceLock::new();
    *T.get_or_init(|| env_u32("JDRUBY_JIT_CALLS", if baseline::threshold() == u32::MAX { 200 } else { 10000 }))
}
/// Loop back edges (summed over activations) before a function is compiled
/// (`JDRUBY_JIT_LOOPS`).
fn loop_threshold() -> u32 {
    static T: OnceLock<u32> = OnceLock::new();
    *T.get_or_init(|| env_u32("JDRUBY_JIT_LOOPS", if baseline::threshold() == u32::MAX { 2000 } else { 100000 }))
}
fn tier_log() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var_os("JDRUBY_TIERLOG").is_some())
}

/// Driver hooks (ADR-0002). `compile` runs on the compiler thread: it
/// compiles function `fi` of the given program (and its blocks) with the
/// interpreter's metas (`(func index, meta address)` for every function) and,
/// when `osr` is a block index, the loop-entry variant entering it; it must
/// not touch the Ruby heap or the runtime. The returned `Finish` runs on a
/// Ruby thread at a safe point (module init: symbol interning) and yields
/// (function, loop entry) code addresses.
pub struct Hooks {
    pub optimize: fn(&Program) -> Program,
    /// OSR: a copy of the program where only function `fi` is optimised,
    /// keeping its blocks and registers (`jdruby_opt::optimize_osr`).
    pub optimize_osr: fn(&Program, usize) -> Program,
    /// The last argument: compile without typed speculation (a recompile
    /// after repeated failed-guard deopts, ADR-0003).
    /// The OSR argument: (entry block, registers in the interpreter's array).
    pub compile: fn(&Program, usize, Option<(usize, u32)>, &[(usize, u64)], &[(u32, u32, u32)]) -> Result<Finish, String>,
}
pub type Finish = Box<dyn FnOnce() -> (usize, usize) + Send>;
static HOOKS: OnceLock<Hooks> = OnceLock::new();
pub fn set_hooks(h: Hooks) {
    let _ = HOOKS.set(h);
}

// ---------------------------------------------------------------------------
// modules and function records

#[repr(C)]
pub struct IFunc {
    /// Must stay the first field: `&IFunc as *const FuncMeta` is the meta.
    pub meta: FuncMeta,
    // cg29: fields ordered by size (8-byte, then 4-byte, then 1-byte) so
    // repr(C) adds no padding: 216 B per IFunc instead of 232 (47k on Rails)
    module: *const Module,
    /// Decoded ops (null until the first call; `release_code` frees those
    /// of run-once bodies when they return).
    code: std::sync::atomic::AtomicPtr<Code>,
    compiled: AtomicUsize,
    // boxed on first use (cg26: 8 B instead of 24 in every IFunc; most never OSR)
    osr: UnsafeCell<Option<Box<Vec<(u32, usize)>>>>,
    /// Baseline-tier code of `code()` (`baseline.rs`): 0 = none yet,
    /// 1 = not compilable, else the address of a `baseline::BlFn`.
    bl: AtomicUsize,
    /// Baseline fast entry (a `JdFn` that builds the frame itself; 0 = none):
    /// baseline call sites call it directly instead of `tramp`.
    blx: AtomicUsize,
    fi: u32,
    magic: u32,
    /// Activations of a `REL_ONCE` function now running.
    active: AtomicU32,
    /// Executions of cold send sites of its baseline code (`bl_op_cold`).
    cold: AtomicU32,
    calls: AtomicU32,
    loops: AtomicU32,
    /// Deoptimisations of this function's compiled code (ADR-0003).
    deopts: AtomicU32,
    /// Run-once bodies (top level, eval entry, class body): `REL_*`.
    rel: std::sync::atomic::AtomicU8,
    /// 1 once a compile was attempted (success or failure).
    tried: std::sync::atomic::AtomicU8,
    /// Recompiles without typed speculation requested (saturates; < 3 allowed).
    respec: std::sync::atomic::AtomicU8,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<IFunc>() <= std::mem::size_of::<FuncMeta>() + 80, "IFunc grew padding (cg29, cg31)");

impl IFunc {
    /// Counts a respec request: true while fewer than 3 were made.
    fn respec_ok(&self) -> bool {
        self.respec.fetch_update(Relaxed, Relaxed, |v| Some(v.saturating_add(1))).unwrap_or(u8::MAX) < 3
    }
}
unsafe impl Sync for IFunc {}
unsafe impl Send for IFunc {}

pub struct Module {
    pub prog: jdruby_ir::ProgCell,
    /// cg32: the `IFunc`s of the functions that are not compact lazy-def
    /// stubs, in function order; read through `func(fi)` (`fidx`).
    funcs: Box<[IFunc]>,
    /// cg32: function -> index into `funcs`, or `FI_STUB | i`: compact stub
    /// `i`, its `IFunc` made on first use (`stubs[i]`, `stub_func`).
    fidx: Box<[u32]>,
    stubs: Box<[StubSlot]>,
    /// cg32: index in `MODS` (compact stub references name the module by it).
    midx: u32,
    syms: Vec<Value>,
    /// cg32: the compile-side fields, boxed on the first compile job or
    /// deopt (most modules never compile).
    jit: OnceLock<Box<ModJit>>,
    /// Env of the last activation of an Eval-kind entry (binding adoption).
    eval_env: Cell<Value>,
    /// Deopt module (ADR-0003): the interpreter's copy of a program that was
    /// compiled (the optimised program, or an OSR program). It only resumes
    /// deoptimised activations: it never promotes, and every function it
    /// references by index (literal blocks, method and class bodies) is the
    /// owning module's `IFunc` (`lits`), the one compiled code references.
    lits: Cell<*const Module>,
    /// Held by readers of other functions' bodies off the Ruby thread (the
    /// compiler thread's optimisers) and by `release_hir`.
    hir_lock: std::sync::Mutex<()>,
    /// Lowers the module's program again from its source (file + source
    /// hash, kept by the loader: `set_relower`): a run-once body whose HIR
    /// was released gets it back from there when it is entered again. Only
    /// modules with one release HIR.
    relower: OnceLock<Relower>,
    /// A compile job was submitted for this module: its bodies are never
    /// dropped again (lazy lowering, `release_lazy`).
    jitted: std::sync::atomic::AtomicBool,
    /// Lowers a lazy def of this module (cg24, `set_lazy_def`).
    lazy_hook: OnceLock<LazyHook>,
    /// A lazy-def module (cg24): its entry function `.0` is reached through
    /// the stub `IFunc` `.1` of the defining module (method entries hold
    /// the stub's meta), so compiled code refers to that one.
    alias: Option<(u32, usize)>,
    /// cg26: a lazy-def module: (defining module, its `LazyDef`), to lower
    /// the program again (normally a `.defs` cache read) when a compile job
    /// needs bodies whose HIR was dropped after decoding (`drop_hir`).
    refetch: OnceLock<Box<(usize, jdruby_ir::LazyDef)>>,
    /// Some function of this module had its HIR dropped (`drop_hir`).
    hir_dropped: std::sync::atomic::AtomicBool,
    /// `prog.symbols` was emptied (cg29 `sym_drop_on`); `restore_syms`.
    syms_dropped: std::sync::atomic::AtomicBool,
    /// cg32: `relower` reads a validated HIR cache entry (cheap, same
    /// numbering): decoded bodies of this file module may drop their HIR.
    relower_cached: std::sync::atomic::AtomicBool,
    /// cg31: `FuncMeta::file` of every function points here (`prog.file`).
    file_ref: StrRef,
}

/// cg32: `Module::jit`.
#[derive(Default)]
struct ModJit {
    // cg26: most modules never compile
    opt: OnceLock<Box<Program>>,
    /// Deopt module of `opt` (the whole-program optimised compile).
    dopt: OnceLock<&'static Module>,
    /// Deopt modules of OSR compiles, by root function.
    dosr: UnsafeCell<Option<Box<Vec<(u32, &'static Module)>>>>,
    /// Typed speculations of `opt` that failed (function, block, inst).
    bans: UnsafeCell<Option<Box<Vec<(u32, u32, u32)>>>>,
}

impl Module {
    fn jit(&self) -> &ModJit {
        self.jit.get_or_init(Default::default)
    }
    /// Number of functions (= `prog.funcs.len()` at load).
    #[inline]
    fn nfuncs(&self) -> usize {
        self.fidx.len()
    }
    /// The `IFunc` of function `fi` (a compact stub's is made now).
    #[inline]
    fn func(&self, fi: usize) -> &'static IFunc {
        let s = self.fidx[fi];
        if s & FI_STUB == 0 {
            // SAFETY: modules (and so `funcs`) are leaked, never freed
            return unsafe { &*self.funcs.as_ptr().add(s as usize) };
        }
        self.stub_func(fi, s)
    }
    /// The `IFunc` of `fi` if it exists (a compact stub not used yet: None).
    fn func_opt(&self, fi: usize) -> Option<&'static IFunc> {
        let s = *self.fidx.get(fi)?;
        if s & FI_STUB == 0 {
            return Some(unsafe { &*self.funcs.as_ptr().add(s as usize) });
        }
        unsafe { self.stubs[(s & !FI_STUB) as usize].f.load(std::sync::atomic::Ordering::Acquire).as_ref() }
    }
    /// Every existing `IFunc` (compact stubs not used yet are skipped).
    fn funcs_iter(&self) -> impl Iterator<Item = &'static IFunc> + '_ {
        (0..self.nfuncs()).filter_map(|i| self.func_opt(i))
    }
    /// A compact stub reference for `def` of function `fi` while its
    /// `IFunc` does not exist (`RMe::meta` turns it into one).
    fn stub_ref(&self, fi: usize) -> Option<*const FuncMeta> {
        let s = self.fidx[fi];
        if s & FI_STUB == 0 || !self.stubs[(s & !FI_STUB) as usize].f.load(std::sync::atomic::Ordering::Acquire).is_null() {
            return None;
        }
        Some((((self.midx as usize) << 32) | (fi << 1) | 1) as *const FuncMeta)
    }
    #[cold]
    #[inline(never)]
    fn stub_func(&self, fi: usize, s: u32) -> &'static IFunc {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        let slot = &self.stubs[(s & !FI_STUB) as usize];
        let p = slot.f.load(Acquire);
        if !p.is_null() {
            return unsafe { &*p };
        }
        // Rust heap only (no GC object): safe wherever a meta is read;
        // two threads/fibers racing: one wins, the other's copy is dropped
        let b = Box::into_raw(Box::new(mk_ifunc(self, fi, false, Some(slot.pn))));
        match slot.f.compare_exchange(std::ptr::null_mut(), b, AcqRel, Acquire) {
            Ok(_) => {
                STUB_STATS[1].fetch_add(1, Relaxed);
                unsafe { &*b }
            }
            Err(cur) => {
                drop(unsafe { Box::from_raw(b) });
                unsafe { &*cur }
            }
        }
    }
    /// Makes every compact stub's `IFunc` (before a compile job: it
    /// addresses every function's meta).
    fn stubs_all(&self) {
        for fi in 0..self.nfuncs() {
            if self.fidx[fi] & FI_STUB != 0 {
                self.func(fi);
            }
        }
    }
}

const FI_STUB: u32 = 1 << 31;

/// cg32: a compact lazy-def stub: its `IFunc` once made, and its interned
/// parameter names (16 B + the 4 B `fidx` entry instead of a 192 B `IFunc`).
struct StubSlot {
    f: std::sync::atomic::AtomicPtr<IFunc>,
    pn: *const u64,
}
/// cg32: compact stubs created at load / materialised.
pub static STUB_STATS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

/// cg32 `JDRUBY_STUB_COMPACT=0`: every lazy-def stub gets its `IFunc` at
/// load (the old eager path).
fn stub_compact_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| {
        let on = std::env::var("JDRUBY_STUB_COMPACT").as_deref() != Ok("0");
        if on {
            let _ = rt::ME_STUB_HOOK.set(stub_hook);
            let _ = rt::ME_STUB_ARITY.set(stub_arity);
        }
        on
    })
}

/// Module and function of a compact stub reference (`Module::stub_ref`).
fn stub_target(tag: *const FuncMeta) -> Option<(&'static Module, usize)> {
    let t = tag as usize;
    let (mi, fi) = (t >> 32, (t & 0xffff_ffff) >> 1);
    let p = *MODS.lock().unwrap_or_else(|e| e.into_inner()).get(mi)?;
    // SAFETY: modules are leaked, never freed
    let m = unsafe { &*(p as *const Module) };
    (fi < m.nfuncs()).then_some((m, fi))
}

fn stub_hook(tag: *const FuncMeta) -> *const FuncMeta {
    stub_target(tag).map_or(std::ptr::null(), |(m, fi)| &m.func(fi).meta as *const FuncMeta)
}

/// `rb_method_entry_arity` from the stub's parameters (runtime entry.rs
/// `me_arity_from_meta`, same formula).
fn stub_arity(tag: *const FuncMeta) -> i32 {
    let Some((m, fi)) = stub_target(tag) else { return -1 };
    let pr = &m.prog.funcs[fi].params;
    let req = (pr.req + pr.post) as i32 + pr.kw.iter().any(|k| k.1) as i32;
    if pr.rest || pr.opt > 0 {
        -(req + 1)
    } else {
        req
    }
}

/// cg32: the metas' interned name arrays (kw/env/param names) of every
/// module, bytes: modules are never freed, so the arrays are leaked.
static META_ARRAY_BYTES: AtomicUsize = AtomicUsize::new(0);

/// Lowers lazy def `d` of a module (`Program::lazy`, cg24): a program whose
/// entry is the method (`jdruby_lower::lower_def`), or an error message.
pub type LazyHook = Box<dyn Fn(&jdruby_ir::LazyDef) -> Result<Program, String> + Send + Sync>;

/// Gives module `m` the way to lower its lazy defs (without one, calling a
/// stub raises).
pub fn set_lazy_def(m: &Module, h: LazyHook) {
    let _ = m.lazy_hook.set(h);
}

/// Lazy defs: stubs created at load / lowered on their first call / failed.
pub static LAZYDEF_STATS: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];

/// See `Module::relower`: returns the same program `load` got (None: the
/// source changed or is gone).
/// The argument: lower only some method bodies (`(symbols, def_spans,
/// wanted functions)` of the loaded program, cg22 lazy lowering; None: all).
pub type Relower = Box<dyn Fn(Option<Partial>) -> Option<Program> + Send + Sync>;
/// See `Relower`.
pub type Partial = std::sync::Arc<(Vec<String>, Vec<(u32, u32, u32)>, Vec<u32>)>;

/// Gives module `m` a way to rebuild its HIR from source; with one, the HIR
/// of its run-once bodies is released after they ran (`release_hir`).
pub fn set_relower(m: &Module, r: Relower) {
    let _ = m.relower.set(r);
}

/// cg32: `m`'s relower reads its validated HIR cache entry (falls back to
/// lowering the source): decoded bodies drop their HIR (`drop_hir`).
pub fn set_relower_cached(m: &Module) {
    m.relower_cached.store(true, Relaxed);
}

impl Module {
    /// Module whose functions index-based references resolve to.
    fn lits(&self) -> &'static Module {
        let l = self.lits.get();
        unsafe { &*(if l.is_null() { self as *const Module } else { l }) }
    }
    fn is_deopt(&self) -> bool {
        !self.lits.get().is_null()
    }
    pub fn entry_meta(&self) -> *const FuncMeta {
        let e = self.prog.entry.map(|e| e.0 as usize).unwrap_or(0);
        &self.func(e).meta
    }
}

fn intern(s: &str) -> u64 {
    unsafe { rt::jd_rt_intern(s.as_ptr(), s.len()).0 }
}

fn kw_perm(p: &jdruby_ir::Params) -> Vec<usize> {
    let mut v: Vec<usize> = (0..p.kw.len()).filter(|&i| p.kw[i].1).collect();
    v.extend((0..p.kw.len()).filter(|&i| !p.kw[i].1));
    v
}

/// Builds the metas of every function of `prog` (code is decoded lazily, on
/// the first call). The runtime must be initialised (symbols are interned).
pub fn load(prog: Program) -> &'static Module {
    load_with(prog, None, std::ptr::null(), std::ptr::null())
}

/// Link a fresh eval module to its lexical scope before it starts running.
///
/// # Safety
/// `parent` must be null or permanent function metadata describing the
/// binding's environment used for lowering and execution.
pub unsafe fn load_eval(prog: Program, parent: *const FuncMeta) -> &'static Module {
    load_with(prog, None, std::ptr::null(), parent)
}

/// `load`; `alias`: the stub this lazy-def program's entry replaces (cg24).
fn load_with(mut prog: Program, alias: Option<&'static IFunc>, eager_file: *const StrRef, eval_parent: *const FuncMeta) -> &'static Module {
    prog.register_locals.sort_unstable_by_key(|(fi, _)| *fi);
    prog.outer_names.sort_unstable_by_key(|(fi, _)| *fi);
    shrink_prog(&mut prog);
    if hir_drop_on() {
        // cg26: a lazy def's stub body (`nil`) is only read by a compile of
        // this module: `restore_stubs` puts it back there
        for fi in 0..prog.funcs.len() {
            if prog.is_lazy_stub(fi as u32) {
                prog.funcs[fi].blocks = vec![];
            }
        }
    }
    LAZYDEF_STATS[0].fetch_add(prog.lazy.len(), Relaxed);
    let alias = alias.and_then(|a| prog.entry.map(|e| (e.0, a as *const IFunc as usize)));
    let syms: Vec<Value> = prog.symbols.iter().enumerate().map(|(i, s)| match prog.encoded_symbol(i) {
        Some((b, enc)) => unsafe { rt::jd_rt_intern_encoded(b.as_ptr(), b.len(), enc.as_ptr(), enc.len()) },
        None => Value(intern(s)),
    }).collect();
    let m: &'static mut Module = Box::leak(Box::new(Module {
        prog: jdruby_ir::ProgCell::new(prog),
        funcs: Box::new([]),
        fidx: Box::new([]),
        stubs: Box::new([]),
        midx: u32::MAX,
        syms,
        jit: OnceLock::new(),
        eval_env: Cell::new(NIL),
        lits: Cell::new(std::ptr::null()),
        hir_lock: std::sync::Mutex::new(()),
        relower: OnceLock::new(),
        jitted: std::sync::atomic::AtomicBool::new(false),
        lazy_hook: OnceLock::new(),
        alias,
        refetch: OnceLock::new(),
        hir_dropped: std::sync::atomic::AtomicBool::new(false),
        syms_dropped: std::sync::atomic::AtomicBool::new(false),
        relower_cached: std::sync::atomic::AtomicBool::new(false),
        file_ref: StrRef { ptr: std::ptr::null(), len: 0 },
    }));
    let once = once_bodies(&m.prog);
    m.file_ref = StrRef { ptr: m.prog.file.as_ptr(), len: m.prog.file.len() };
    install_funcs(m, &once);
    if let Some(e) = m.prog.entry.filter(|id| m.prog.funcs[id.0 as usize].kind == FuncKind::Eval) {
        m.funcs[m.fidx[e.0 as usize] as usize].meta.parent = eval_parent;
    }
    if !eager_file.is_null() {
        // A regexp literal (including /o) is keyed by module identity.
        // Entering with tracing must preserve that identity.
        for f in &mut m.funcs {
            f.meta.file = eager_file;
        }
    }
    load_finish(m)
}

/// cg32: the `IFunc`s of a new module (compact stubs get a slot only).
fn install_funcs(m: &mut Module, once: &[bool]) {
    let compact = stub_compact_on() && !m.prog.lazy.is_empty();
    let n = m.prog.funcs.len();
    let (mut fs, mut fidx, mut st) = (Vec::with_capacity(n), Vec::with_capacity(n), vec![]);
    for fi in 0..n {
        if compact && m.prog.is_lazy_stub(fi as u32) {
            fidx.push(FI_STUB | st.len() as u32);
            // the parameter names are dropped from the HIR below: kept here
            st.push(StubSlot { f: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()), pn: param_names_of(&m.prog.funcs[fi].params) });
            continue;
        }
        fidx.push(fs.len() as u32);
        fs.push(mk_ifunc(m, fi, once[fi], None));
    }
    STUB_STATS[0].fetch_add(st.len(), Relaxed);
    m.funcs = fs.into_boxed_slice();
    m.fidx = fidx.into_boxed_slice();
    m.stubs = st.into_boxed_slice();
}

// cg32: leaked like the module itself (no per-module Vec of them)
fn arr(v: Vec<u64>) -> *const u64 {
    if v.is_empty() {
        return std::ptr::null();
    }
    META_ARRAY_BYTES.fetch_add(v.len() * 8, Relaxed);
    Box::leak(v.into_boxed_slice()).as_ptr()
}

/// Interned parameter names in slot order, keywords in `kw_perm` order (null: unknown).
fn param_names_of(pr: &jdruby_ir::Params) -> *const u64 {
    if pr.names.is_empty() || pr.names.len() != pr.slot_count() as usize {
        return std::ptr::null();
    }
    let perm = kw_perm(pr);
    let mut names = pr.names.clone();
    let kwbase = (pr.req + pr.opt + pr.rest as u32 + pr.post) as usize;
    if kwbase + perm.len() <= names.len() {
        for (j, &k) in perm.iter().enumerate() {
            names[kwbase + j] = pr.names[kwbase + k].clone();
        }
    }
    arr(names.iter().map(|s| intern(s)).collect())
}

/// The `IFunc` of function `fi` of `m` (`pn`: its parameter names when the
/// HIR no longer has them).
fn mk_ifunc(m: &Module, fi: usize, once: bool, pn: Option<*const u64>) -> IFunc {
    let mp = m as *const Module;
    let file: *const StrRef = &m.file_ref;
    let f = &m.prog.funcs[fi];
    // Lazy method bodies inherit the source kind of their defining stub.
    let evaluated = m.prog.entry.is_some_and(|e| m.prog.funcs[e.0 as usize].kind == FuncKind::Eval)
        || m.alias.is_some_and(|(_, stub)| unsafe { (*(stub as *const IFunc)).meta.flags & jdruby_abi::FUNC_EVAL_SOURCE != 0 });
    {
        let pr = &f.params;
        let perm = kw_perm(pr);
        let kw_names = arr(perm.iter().map(|&i| m.syms[pr.kw[i].0 .0 as usize].0).collect());
        let outer = &m.prog.outer_names;
        let captures = outer.binary_search_by_key(&(fi as u32), |(id, _)| *id)
            .map_or(&[][..], |i| outer[i].1.as_slice());
        let writes = env_write_words(m.prog.slot_writes(fi), f.env_slots.len());
        let has_writes = writes.len() != 0;
        let mut names = Vec::with_capacity(f.env_slots.len() + usize::from(!captures.is_empty()) + captures.len() + writes.len());
        names.extend(f.env_slots.iter().map(|s| intern(s)));
        if !captures.is_empty() {
            names.push(captures.len() as u64);
            names.extend(captures.iter().map(|(name, write, assignments)| intern(name) | outer_var_flags(*write, *assignments)));
        }
        names.extend(writes);
        let env_names = arr(names);
        let param_names = match pn {
            Some(p) => p,
            None => param_names_of(pr),
        };
        let mut slot = pr.req + pr.opt;
        let rest_slot = if pr.rest { slot as i32 } else { -1 };
        slot += pr.rest as u32 + pr.post + pr.kw.len() as u32;
        let kwrest_slot = if pr.kwrest { slot as i32 } else { -1 };
        slot += pr.kwrest as u32;
        let block_slot = if pr.block { slot as i32 } else { -1 };
        let mut pflags = 0u32;
        if pr.no_kwargs {
            pflags |= PARAM_NO_KWARGS;
        }
        if pr.forward_all {
            pflags |= PARAM_FORWARD_ALL;
        }
        if pr.autosplat {
            pflags |= PARAM_BLOCK_AUTOSPLAT;
        }
        if pr.is_simple() {
            pflags |= PARAM_SIMPLE;
        }
        let kind = match f.kind {
            FuncKind::Top => jdruby_abi::FuncKind::Top,
            FuncKind::Method => jdruby_abi::FuncKind::Method,
            FuncKind::Block => jdruby_abi::FuncKind::Block,
            FuncKind::Lambda => jdruby_abi::FuncKind::Lambda,
            FuncKind::ClassBody => jdruby_abi::FuncKind::ClassBody,
            FuncKind::Eval => jdruby_abi::FuncKind::Eval,
        };
        IFunc {
            meta: FuncMeta {
                name: StrRef { ptr: f.name.as_ptr(), len: f.name.len() },
                file,
                line: f.line,
                kind,
                params: ParamSpec {
                    req: pr.req,
                    opt: pr.opt,
                    post: pr.post,
                    rest_slot,
                    kw_names,
                    kw_count: pr.kw.len() as u32,
                    kw_required: pr.kw.iter().filter(|k| k.1).count() as u32,
                    kwrest_slot,
                    block_slot,
                    flags: pflags,
                },
                env_slots: f.env_slots.len() as u32,
                env_names,
                flags: (if f.full_env { FUNC_FULL_ENV } else { 0 })
                    | (if !captures.is_empty() { FUNC_OUTER_VARS } else { 0 })
                    | (if has_writes { FUNC_ENV_WRITES } else { 0 })
                    | (if evaluated { jdruby_abi::FUNC_EVAL_SOURCE } else { 0 })
                    | (if f.kind == FuncKind::Method && !pr.block && !pr.forward_all && !pr.uses_block { jdruby_abi::FUNC_IGNORES_BLOCK } else { 0 })
                    | (if jdruby_ir::blkesc::blk_noescape(&m.prog, fi, f) { jdruby_abi::FUNC_BLK_NOESCAPE } else { 0 })
                    | (if jdruby_ir::blkesc::blk_lazy_env(&m.prog, fi, f) { jdruby_abi::FUNC_BLK_LAZY_ENV } else { 0 }),
                param_names,
                parent: std::ptr::null(),
            },
            magic: MAGIC,
            module: mp,
            fi: fi as u32,
            code: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
            rel: std::sync::atomic::AtomicU8::new(
                if m.prog.is_lazy_stub(fi as u32) {
                    REL_STUB
                } else if once {
                    REL_ONCE_HIR
                } else if matches!(f.kind, FuncKind::Top | FuncKind::ClassBody | FuncKind::Eval) {
                    REL_ONCE
                } else {
                    REL_NEVER
                },
            ),
            active: AtomicU32::new(0),
            cold: AtomicU32::new(0),
            compiled: AtomicUsize::new(0),
            // `hot def` promotes on its 2nd call, `cold def` is never promoted by its call count (the counter
            // starts past every threshold; loops still OSR; docs/annotations.md)
            calls: AtomicU32::new(match m.prog.annot(fi).map_or(0, |a| a.hints) {
                h if h & jdruby_ir::HINT_COLD != 0 => u32::MAX / 2,
                h if h & jdruby_ir::HINT_HOT != 0 => call_threshold().saturating_sub(2),
                _ => 0,
            }),
            loops: AtomicU32::new(0),
            tried: std::sync::atomic::AtomicU8::new(0),
            osr: UnsafeCell::new(None),
            deopts: AtomicU32::new(0),
            respec: std::sync::atomic::AtomicU8::new(0),
            bl: AtomicUsize::new(0),
            blx: AtomicUsize::new(0),
        }
    }
}

/// The rest of `load_with` once the `IFunc`s exist.
fn load_finish(m: &'static mut Module) -> &'static Module {
    let mp = m as *const Module;
    // Captures live on the block's FuncMeta, including after HIR release,
    // relowering or promotion. Compact def stubs have no block bodies yet.
    m.prog.get_mut().outer_names = Vec::new();
    m.prog.get_mut().env_writes = Vec::new();
    if hir_drop_on() {
        // cg26: parameter names live on as interned symbols in the metas
        // (`param_names`); nothing reads the strings after this point
        // cg30: then the (now name-free) Params are shared process-wide:
        // most functions have one of a few hundred shapes
        let share = params_share_on();
        let mut tab = PARAMS_TAB.lock().unwrap_or_else(|e| e.into_inner());
        let tab = tab.get_or_insert_with(Default::default);
        for f in m.prog.get_mut().funcs.iter_mut() {
            if !f.params.names.is_empty() {
                std::sync::Arc::make_mut(&mut f.params).names = Vec::new();
            }
            if share {
                match tab.get(&f.params) {
                    Some(p) => f.params = p.clone(),
                    None => {
                        tab.insert(f.params.clone());
                    }
                }
            }
        }
    }
    if sym_drop_on() && m.prog.encoded_symbols.is_empty() {
        // cg29: symbol names live on in the symbol table (`m.syms`); the
        // strings come back from there for a compile (`restore_syms`)
        m.prog.get_mut().symbols = Vec::new();
        m.syms_dropped.store(true, Relaxed);
    }
    {
        let mut g = MODS.lock().unwrap_or_else(|e| e.into_inner());
        m.midx = g.len() as u32;
        g.push(mp as usize);
    }
    // Eval roots already have their binding's parent from load_with.
    for fi in 0..m.nfuncs() {
        if m.fidx[fi] & FI_STUB != 0 {
            continue; // a method
        }
        let f = &m.prog.funcs[fi];
        if let Some(c) = m.prog.binding_parent(f) {
            let p = match m.alias {
                // the method's frames run under the stub's meta
                Some((e, a)) if e == c.0 => unsafe { &(*(a as *const IFunc)).meta as *const FuncMeta },
                _ => &m.func(c.0 as usize).meta as *const FuncMeta,
            };
            let i = m.fidx[fi] as usize;
            m.funcs[i].meta.parent = p;
        }
    }
    m
}

thread_local! {
    /// Function to run for the next trampoline entry whose `data` is a cref
    /// (class bodies through `jd_rt_exec_body`, the main script via
    /// `run_main`).
    static NEXT: Cell<*const IFunc> = const { Cell::new(std::ptr::null()) };
}

/// The main script's entry for `jdruby_runtime::run_main`: the trampoline,
/// primed to run the entry function of `m` on its next cref-data entry.
pub fn main_entry(m: &'static Module) -> (JdFn, *const FuncMeta) {
    let e = m.prog.entry.map(|e| e.0 as usize).unwrap_or(0);
    NEXT.with(|n| n.set(m.func(e)));
    (tramp as JdFn, &m.func(e).meta)
}

/// Runs the entry function of `m` (loader, eval) and returns its result and,
/// for Eval-kind entries, the env it created (`Value(0)` if none).
pub unsafe fn run_entry(m: &'static Module, th: *mut ThreadHead, self_: Value, data: Value) -> (Value, Value) {
    run_entry_blk(m, th, self_, data, NIL)
}
/// `run_entry` with block `blk` (eval code: the block of the binding's frame, so `yield` works).
pub unsafe fn run_entry_blk(m: &'static Module, th: *mut ThreadHead, self_: Value, data: Value, blk: Value) -> (Value, Value) {
    let e = m.prog.entry.map(|e| e.0 as usize).unwrap_or(0);
    m.eval_env.set(Value(0));
    let r = enter(m.func(e), th, self_, 0, std::ptr::null(), blk, data);
    (r, m.eval_env.replace(Value(0)))
}

// ---------------------------------------------------------------------------
// decoded code

type R = u32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BinK {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Aref,
    Lshift,
}

enum Blk {
    None,
    Lit(*const IFunc),
    Pass(R),
}

struct SendOp {
    dst: R,
    recv: R,
    name: Value,
    args: Regs,
    blk: Blk,
    flags: u64,
    cc: UnsafeCell<CallCache>,
    /// Baseline code only: the entry `cc` held before its last refill (a
    /// second way for sites that see two receiver classes).
    cc2: UnsafeCell<CallCache>,
}

/// Per-site fstring caching of frozen literals (`JDRUBY_FSTR_CACHE=0`: off,
/// every evaluation looks the literal up in the fstring table).
pub fn fstr_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_FSTR_CACHE").as_deref() != Ok("0"))
}

#[inline]
unsafe fn fstr_op(th: *mut ThreadHead, n: u32, fl: u32, p: *const u8, c: &UnsafeCell<Value>) -> Value {
    let v = *c.get();
    if !v.is_undef() {
        return v;
    }
    let v = rt::assume::jd_rt_fstr_site(th, p, n as usize, fl as u64);
    *c.get() = v;
    v
}

/// cg25: constant regexp literal through its per-site cell (UNDEF: raised).
#[inline]
unsafe fn relit_op(th: *mut ThreadHead, src: Value, opts: u64, c: &UnsafeCell<Value>) -> Value {
    let v = *c.get();
    if !v.is_undef() {
        return v;
    }
    let v = rt::assume::jd_rt_regexp_lit(th, src, opts);
    if !v.is_undef() {
        *c.get() = v;
    }
    v
}

/// cg31: a thin register list (8 B instead of `Box<[R]>`'s 16): one
/// allocation `[len, regs...]`; the empty list points at a static.
struct Regs(std::ptr::NonNull<R>);
static REGS_EMPTY: [R; 1] = [0];
impl Regs {
    fn new(v: &[R]) -> Regs {
        if v.is_empty() {
            return Regs(std::ptr::NonNull::from(&REGS_EMPTY[0]));
        }
        let mut b: Vec<R> = Vec::with_capacity(v.len() + 1);
        b.push(v.len() as R);
        b.extend_from_slice(v);
        let p = Box::into_raw(b.into_boxed_slice()) as *mut R;
        Regs(unsafe { std::ptr::NonNull::new_unchecked(p) })
    }
}
impl std::ops::Deref for Regs {
    type Target = [R];
    #[inline]
    fn deref(&self) -> &[R] {
        unsafe {
            let p = self.0.as_ptr();
            std::slice::from_raw_parts(p.add(1), *p as usize)
        }
    }
}
impl Drop for Regs {
    fn drop(&mut self) {
        unsafe {
            let p = self.0.as_ptr();
            let n = *p as usize;
            if n != 0 {
                drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, n + 1)));
            }
        }
    }
}

/// cg31 wide operands of `Op` (each behind one Box so `Op` stays 16 B).
struct StrLit {
    p: *const u8,
    n: usize,
    fl: u64,
}
/// Frozen literal: the fstring, resolved on first evaluation and cached in
/// `c` (pinned and rooted by the fstring table: assume.rs `jd_rt_fstr_site`).
struct FStrLit {
    n: u32,
    fl: u32,
    p: *const u8,
    c: UnsafeCell<Value>,
}
/// Constant regexp literal (cg25): source reg, opts | site << 32, cell.
struct ReSite {
    src: R,
    o: u64,
    c: UnsafeCell<Value>,
}
/// A name (symbol) and its site cache (ivars, constants).
struct NamedSc {
    name: Value,
    sc: UnsafeCell<SlotCache>,
}
struct ScopedSite {
    b: R,
    name: Value,
    c: UnsafeCell<ic_const::ScopedIc>,
}
struct YieldSite {
    args: Regs,
    fl: u64,
}
struct FrameSite {
    func: *const IFunc,
    recv: R,
    data: R,
}

enum Op {
    Imm(R, Value),
    SelfV(R),
    Mov(R, R),
    Str(R, Box<StrLit>),
    /// Frozen literal (`FStrLit`).
    FStr(R, Box<FStrLit>),
    /// Constant regexp literal (cg25): the shared per-site Regexp
    /// (assume.rs `jd_rt_regexp_lit`, pinned), cached after the first
    /// evaluation.
    ReLit(R, Box<ReSite>),
    /// hops == NOH: own env (depth 0); else `outer` followed `hops` parents.
    EnvGet(R, u32, u32),
    EnvSet(u32, u32, R),
    /// (dst, name + cache)
    IvarGet(R, Box<NamedSc>),
    /// (src, name + cache)
    IvarSet(R, Box<NamedSc>),
    ConstLex(R, Box<NamedSc>),
    /// yj2 ic_const.rs: `::Name` (words [serial, value]).
    ConstTop(R, Box<NamedSc>),
    /// yj2 ic_const.rs: `base::Name` (dst, base, name, [serial, base, value]).
    ConstScoped(R, Box<ScopedSite>),
    Send(Box<SendOp>),
    Bin(BinK, R, R, R),
    /// (dst, [recv, index, value])
    Aset(R, Box<[R; 3]>),
    Yield(R, Box<YieldSite>),
    Arr(R, Regs),
    Not(R, R),
    IsNil(R, R),
    IsType(R, R, u8),
    Line(u32),
    Position(u32),
    Coverage(jdruby_ir::coverage::Counter),
    Poll,
    /// Inlined-callee virtual frames (only met in resumed compiled code).
    FrameSet(u32),
    FramePush(u32, Box<FrameSite>),
    Gen(Box<Inst>),
    Jump(u32),
    Br(R, u32, u32),
    BrUndef(R, u32, u32),
    Ret(R),
    Raise(R),
    Throw(u64, R),
    Prop,
}

// cg31: 16 B per op (was 32); wide operands live behind a Box.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Op>() == 16, "Op grew past 16 B (cg31)");

struct Code {
    ops: Vec<Op>,
    /// Handler pc per op (NOH = leave the function).
    hand: Vec<u32>,
    /// pc of the first op of each block.
    starts: Vec<u32>,
    nregs: usize,
    /// Registers + bound-argument area + zsuper scratch.
    nslots: usize,
    /// yj7: words of the frame Env area after the slots (0 = heap Env).
    senv: usize,
    /// Why the Env stays on the heap (stats: 1 full_env, 2 large, 3 deopt, 4 kind).
    senv_why: u8,
    /// Computed only if TracePoint subscribes to a method or block entry.
    trace_call_pc: AtomicU32,
}

impl Code {
    /// Handler pc of op `pc` (an empty table: no handlers, cg30).
    #[inline]
    fn hand_at(&self, pc: usize) -> u32 {
        self.hand.get(pc).copied().unwrap_or(NOH)
    }
}

/// cg30: drop the per-op handler table of functions without handlers
/// (`JDRUBY_HAND_COMPACT=0` keeps it).
fn hand_compact_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_HAND_COMPACT").as_deref() != Ok("0"))
}

/// yj7: Envs with more slots than this stay on the heap.
const STACK_ENV_MAX: usize = 32;

fn op_kind(name: &str, argc: usize) -> Option<BinK> {
    Some(match (name, argc) {
        ("+", 1) => BinK::Add,
        ("-", 1) => BinK::Sub,
        ("*", 1) => BinK::Mul,
        ("/", 1) => BinK::Div,
        ("%", 1) => BinK::Mod,
        ("<", 1) => BinK::Lt,
        ("<=", 1) => BinK::Le,
        (">", 1) => BinK::Gt,
        (">=", 1) => BinK::Ge,
        ("==", 1) => BinK::Eq,
        ("!=", 1) => BinK::Ne,
        ("[]", 1) => BinK::Aref,
        ("<<", 1) => BinK::Lshift,
        _ => return None,
    })
}

fn call_flags(fl: &jdruby_ir::CallFlags) -> u64 {
    let mut x = 0;
    if fl.fcall {
        x |= CALL_FCALL;
    }
    if fl.vcall {
        x |= CALL_VCALL;
    }
    if fl.splat {
        x |= CALL_SPLAT;
        if fl.lead != 0 {
            x |= jdruby_abi::CALL_SPLAT_LEAD | (fl.lead as u64) << jdruby_abi::CALL_LEAD_SHIFT;
        }
    }
    if fl.kwargs {
        x |= CALL_KWARGS;
    }
    if fl.assign {
        x |= CALL_ASSIGN;
    }
    x
}

fn zero_cc() -> UnsafeCell<CallCache> {
    UnsafeCell::new(CallCache { words: [0; 4] })
}
fn named_sc(name: Value) -> Box<NamedSc> {
    Box::new(NamedSc { name, sc: UnsafeCell::new(SlotCache { words: [0; 2] }) })
}

/// Env hops for `depth` (see emit.rs `env_at`).
fn env_hops(p: &Program, fi: usize, depth: u32) -> u32 {
    if depth == 0 {
        return NOH;
    }
    let mut hops = 0;
    let mut cur = p.funcs[fi].parent;
    for _ in 1..depth {
        match cur {
            Some(c) => {
                let pf = &p.funcs[c.0 as usize];
                if !pf.env_slots.is_empty() {
                    hops += 1;
                }
                cur = pf.parent;
            }
            None => hops += 1,
        }
    }
    hops
}

/// `JDRUBY_DEAD_TEMPS=0`: do not clear dead temporaries (see `dead_temps`).
fn dead_temps_on() -> bool {
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_DEAD_TEMPS").map_or(true, |v| v != "0"))
}

/// yj5 (rt22's stale-slot finding, bench/gc/rt22_stale.rb): registers of a
/// long-lived frame (top level, class body) keep the last value they held
/// until the frame ends, e.g. `check(make_tree(17))` keeps the dead tree
/// reachable through the conservatively scanned register array. For every
/// register whose occurrences all lie in one block (not its terminator) and
/// whose first occurrence writes it, returns per block the (instruction
/// index, register) after which it is dead, sorted by index; `decode` puts
/// an `Imm(r, nil)` there. Not for deopt modules (resume pcs are
/// `starts[b] + i`).
fn dead_temps(f: &jdruby_ir::Function) -> Vec<Vec<(usize, Reg)>> {
    fn dst_of(i: &Inst) -> Option<Reg> {
        Some(match i {
            Inst::Send { dst, .. } | Inst::Super { dst, .. } | Inst::Yield { dst, .. } | Inst::Array { dst, .. } | Inst::Hash { dst, .. } => *dst,
            Inst::StrConcat { dst, .. } | Inst::Str { dst, .. } | Inst::Move { dst, .. } | Inst::MakeProc { dst, .. } | Inst::Range { dst, .. } => *dst,
            Inst::EnvGet { dst, .. } | Inst::IvarGet { dst, .. } | Inst::GvarGet { dst, .. } | Inst::ConstGet { dst, .. } => *dst,
            Inst::Splat { dst, .. } | Inst::Not { dst, .. } | Inst::IsNil { dst, .. } => *dst,
            _ => return None,
        })
    }
    // per register: (block, last index, valid)
    const MANY: usize = usize::MAX;
    let n = f.nregs as usize;
    let mut blk = vec![MANY - 1; n]; // MANY-1 = unseen, MANY = disqualified
    let mut last = vec![0usize; n];
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, i) in b.insts.iter().enumerate() {
            let mut regs: Vec<Reg> = Vec::new();
            i.clone().map_regs(&mut |r| {
                regs.push(r);
                r
            });
            // `map_regs` does not visit DefModule's base (jdruby-ir lib.rs,
            // the only register operand it skips; checked by reading every
            // `..` pattern there)
            if let Inst::DefModule { base: ConstBase::Scoped(r), .. } = i {
                regs.push(*r);
            }
            let d = dst_of(i);
            for &r in &regs {
                let r = r as usize;
                if r >= n || blk[r] == MANY {
                    continue;
                }
                if blk[r] == MANY - 1 {
                    // first occurrence: must be a pure write
                    let pure = d == Some(r as Reg) && regs.iter().filter(|&&x| x as usize == r).count() == 1;
                    blk[r] = if pure { bi } else { MANY };
                } else if blk[r] != bi {
                    blk[r] = MANY;
                }
                last[r] = ii;
            }
        }
        let mut t = b.term.clone();
        t.map(
            &mut |r| {
                if (r as usize) < n {
                    blk[r as usize] = MANY;
                }
                r
            },
            &mut |x| x,
        );
    }
    let mut out = vec![Vec::new(); f.blocks.len()];
    // not inside loops: a temp there is overwritten by the next iteration,
    // and the extra ops cost (+17% on tier-0 method_call.rb's top-level loop)
    let looped: Vec<bool> = (0..f.blocks.len()).map(|b| on_cycle(f, b)).collect();
    for r in 0..n {
        if blk[r] < MANY - 1 && !looped[blk[r]] {
            out[blk[r]].push((last[r], r as Reg));
        }
    }
    for v in out.iter_mut() {
        v.sort_unstable();
    }
    out
}

fn decode(m: &Module, fi: usize) -> Code {
    let p = &m.prog;
    let f = &p.funcs[fi];
    let kills = if dead_temps_on() && !m.is_deopt() && matches!(f.kind, FuncKind::Top | FuncKind::ClassBody) { dead_temps(f) } else { Vec::new() };
    let mut starts = Vec::with_capacity(f.blocks.len());
    let mut n = 0u32;
    for (bi, b) in f.blocks.iter().enumerate() {
        starts.push(n);
        n += b.insts.len() as u32 + 1 + kills.get(bi).map_or(0, |k| k.len() as u32);
    }
    let st = |b: jdruby_ir::BlockId| starts[b.0 as usize];
    let mut ops = Vec::with_capacity(n as usize);
    let mut hand = Vec::with_capacity(n as usize);
    let mut kwmax = 0usize;
    for (bi, b) in f.blocks.iter().enumerate() {
        let h = b.handler.map(st).unwrap_or(NOH);
        let kb: &[(usize, Reg)] = kills.get(bi).map_or(&[], |k| k.as_slice());
        let mut kn = 0;
        for (ii, i) in b.insts.iter().enumerate() {
            // (after the previous instruction) clear temporaries that died there
            while kn < kb.len() && kb[kn].0 + 1 == ii {
                ops.push(Op::Imm(kb[kn].1, NIL));
                hand.push(h);
                kn += 1;
            }
            let op = match i {
                Inst::Nil(d) => Op::Imm(*d, NIL),
                Inst::True(d) => Op::Imm(*d, Value::TRUE),
                Inst::False(d) => Op::Imm(*d, Value::FALSE),
                Inst::SelfVal(d) => Op::SelfV(*d),
                Inst::Int(d, x) if Value::fixable(*x) => Op::Imm(*d, Value::fixnum(*x)),
                Inst::Sym(d, s) => Op::Imm(*d, m.syms[s.0 as usize]),
                Inst::Float(d, x) if Value::flonum(*x).is_some() => Op::Imm(*d, Value::flonum(*x).unwrap()),
                Inst::Str { dst, s, binary, frozen, mutable } => {
                    let b = &p.strings[s.0 as usize];
                    if *frozen && fstr_cache() && b.len() <= u32::MAX as usize {
                        Op::FStr(*dst, Box::new(FStrLit { n: b.len() as u32, fl: (*binary as u32) | 2, p: b.as_ptr(), c: UnsafeCell::new(Value::UNDEF) }))
                    } else {
                        let fl = (*binary as u64) | ((*frozen as u64) << 1) | ((*mutable as u64) << 3);
                        Op::Str(*dst, Box::new(StrLit { p: b.as_ptr(), n: b.len(), fl }))
                    }
                }
                Inst::Regexp { dst, src, opts, site } if *opts & jdruby_ir::RE_STATIC != 0 && rt::assume::re_cache() => {
                    Op::ReLit(*dst, Box::new(ReSite { src: *src, o: ((*site as u64) << 32) | *opts as u64, c: UnsafeCell::new(Value::UNDEF) }))
                }
                Inst::Move { dst, src } => Op::Mov(*dst, *src),
                Inst::EnvGet { dst, depth, slot } => Op::EnvGet(*dst, env_hops(p, fi, *depth), *slot),
                Inst::EnvSet { depth, slot, src } => Op::EnvSet(env_hops(p, fi, *depth), *slot, *src),
                Inst::IvarGet { dst, name } => Op::IvarGet(*dst, named_sc(m.syms[name.0 as usize])),
                Inst::IvarSet { name, src } => Op::IvarSet(*src, named_sc(m.syms[name.0 as usize])),
                Inst::ConstGet { dst, base: ConstBase::Lexical, name } => {
                    Op::ConstLex(*dst, named_sc(m.syms[name.0 as usize]))
                }
                Inst::ConstGet { dst, base: ConstBase::Top, name } if ic_const::enabled() => {
                    Op::ConstTop(*dst, named_sc(m.syms[name.0 as usize]))
                }
                Inst::ConstGet { dst, base: ConstBase::Scoped(b), name } if ic_const::enabled() => {
                    Op::ConstScoped(*dst, Box::new(ScopedSite { b: *b, name: m.syms[name.0 as usize], c: UnsafeCell::new([0; 3]) }))
                }
                Inst::Send { dst, recv, name, args, blk, flags } => {
                    let nm = rt::sym::sym_str(m.syms[name.0 as usize]);
                    // compat11: an fcall (self[k] op= v) keeps the visibility-free send path
                    let plain = blk.is_none() && !flags.splat && !flags.kwargs && !flags.fcall;
                    if let (Some(k), true) = (op_kind(nm, args.len()), plain) {
                        Op::Bin(k, *dst, *recv, args[0])
                    } else if nm == "[]=" && args.len() == 2 && plain {
                        Op::Aset(*dst, Box::new([*recv, args[0], args[1]]))
                    } else {
                        // `& | ^`: compiled slow path sends without flags
                        let bitop = matches!(nm, "&" | "|" | "^") && args.len() == 1 && plain;
                        let mut fl = if bitop { 0 } else { call_flags(flags) };
                        let blk = match blk {
                            None => Blk::None,
                            Some(BlockArg::Pass(r)) => {
                                fl |= CALL_BLOCK_PASS;
                                Blk::Pass(*r)
                            }
                            Some(BlockArg::Literal(c)) => Blk::Lit(m.lits().func(c.0 as usize)),
                        };
                        Op::Send(Box::new(SendOp {
                            dst: *dst,
                            recv: *recv,
                            name: m.syms[name.0 as usize],
                            args: Regs::new(args),
                            blk,
                            flags: fl,
                            cc: zero_cc(),
                            cc2: zero_cc(),
                        }))
                    }
                }
                Inst::Yield { dst, args, flags } => Op::Yield(*dst, Box::new(YieldSite { args: Regs::new(args), fl: call_flags(flags) })),
                Inst::Array { dst, elems } => Op::Arr(*dst, Regs::new(elems)),
                Inst::Not { dst, src } => Op::Not(*dst, *src),
                Inst::IsNil { dst, src } => Op::IsNil(*dst, *src),
                Inst::IsType { dst, src, ty } => Op::IsType(*dst, *src, *ty as u8),
                Inst::Line(n) => Op::Line(*n),
                Inst::Position(n) => Op::Position(*n),
                Inst::Poll => Op::Poll,
                Inst::FrameSet { slot } => Op::FrameSet(slot.unwrap_or(NOH)),
                Inst::FramePush { slot, func, recv, data } => {
                    Op::FramePush(*slot, Box::new(FrameSite { func: m.lits().func(func.0 as usize), recv: *recv, data: *data }))
                }
                other => {
                    if let Inst::Super { .. } = other {
                        kwmax = kwmax.max(f.params.kw.len());
                    }
                    Op::Gen(Box::new(other.clone()))
                }
            };
            ops.push(op);
            hand.push(h);
        }
        while kn < kb.len() {
            ops.push(Op::Imm(kb[kn].1, NIL));
            hand.push(h);
            kn += 1;
        }
        let t = match &b.term {
            Term::Unset | Term::Propagate => Op::Prop,
            Term::Jump(t) => Op::Jump(st(*t)),
            Term::Branch { cond, then, els } => Op::Br(*cond, st(*then), st(*els)),
            Term::BranchUndef { reg, then, els } => Op::BrUndef(*reg, st(*then), st(*els)),
            Term::Return(r) => Op::Ret(*r),
            Term::Raise(r) => Op::Raise(*r),
            Term::Throw { kind, val } => Op::Throw(
                match kind {
                    ThrowKind::Break => THROW_BREAK,
                    ThrowKind::Return => THROW_RETURN,
                    ThrowKind::Next => THROW_NEXT,
                },
                *val,
            ),
        };
        ops.push(t);
        hand.push(h);
    }
    let nregs = f.nregs as usize;
    let nslots = nregs + f.params.slot_count() as usize + 4 + 2 * kwmax;
    // yj7: frame Env (eval roots, class bodies and deopt code keep a heap Env)
    let ns = f.env_slots.len();
    // full_env (binding/eval/zsuper) is fine: every Binding/eval data escapes the Env
    let senv_why = if ns == 0 {
        0
    } else if ns > STACK_ENV_MAX {
        2
    } else if m.is_deopt() {
        3
    } else if !matches!(f.kind, FuncKind::Method | FuncKind::Block | FuncKind::Lambda) {
        4
    } else {
        0
    };
    let senv = if ns != 0 && senv_why == 0 { rt::stack_env_words(ns) } else { 0 };
    // cg30: functions without handlers (most) keep no per-op table (`Code::hand_at`)
    let mut hand = hand;
    if hand_compact_on() && hand.iter().all(|&h| h == NOH) {
        hand = Vec::new();
    } else {
        hand.shrink_to_fit();
    }
    let mut code = Code { ops, hand, starts, nregs, nslots, senv, senv_why, trace_call_pc: AtomicU32::new(NOH) };
    if rt::COVERAGE_ON.load(Relaxed) && !m.is_deopt() {
        coverage::instrument(m, fi, &mut code, &kills);
    }
    code
}

impl IFunc {
    fn code(&self) -> &Code {
        let p = self.code.load(std::sync::atomic::Ordering::Acquire);
        if !p.is_null() {
            return unsafe { &*p };
        }
        self.decode_slow()
    }
    #[cold]
    fn decode_slow(&self) -> &Code {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        let b = Box::into_raw(Box::new(decode(unsafe { &*self.module }, self.fi as usize)));
        match self.code.compare_exchange(std::ptr::null_mut(), b, AcqRel, Acquire) {
            Ok(_) => {
                drop_hir(self);
                unsafe { &*b }
            }
            Err(cur) => {
                drop(unsafe { Box::from_raw(b) });
                unsafe { &*cur }
            }
        }
    }
    fn module(&self) -> &'static Module {
        unsafe { &*self.module }
    }
    /// OSR entries (bb, code) of this function, allocated on first use.
    /// # Safety
    /// As the former `&mut *self.osr.get()`: the Ruby thread only.
    #[allow(clippy::mut_from_ref)]
    unsafe fn osr_tab(&self) -> &mut Vec<(u32, usize)> {
        (*self.osr.get()).get_or_insert_with(Default::default)
    }
}

// ---------------------------------------------------------------------------
// entry

#[inline]
unsafe fn hdr(v: Value) -> u64 {
    *(v.0 as *const u64)
}

unsafe fn resolve(data: Value) -> &'static IFunc {
    let mut f: *const IFunc = std::ptr::null();
    if data.is_heap() {
        let fl = hdr(data);
        let kind = fl & KIND_MASK;
        if kind == Kind::Proc as u64 {
            f = *((data.0 as *const u8).add(PROC_META_OFF) as *const *const IFunc);
        } else if kind == Kind::Internal as u64 && fl >> FL_KIND_SHIFT == rt::INT_ME {
            // cg32: RMe::meta (a compact stub reference gets its IFunc now)
            f = rt::rme(data).meta() as *const IFunc;
        }
    }
    if f.is_null() {
        f = NEXT.with(|n| n.replace(std::ptr::null()));
    }
    if f.is_null() || (*f).magic != MAGIC {
        eprintln!("jdruby: interpreter trampoline entered without an interpreted function");
        std::process::abort();
    }
    &*f
}

/// Code to register for `f`: its compiled code once promoted, else the
/// trampoline.
#[inline]
fn code_of(f: &IFunc) -> JdFn {
    match f.compiled.load(Relaxed) {
        0 => tramp as JdFn,
        c => unsafe { std::mem::transmute::<usize, JdFn>(c) },
    }
}

/// The `JdFn` of every interpreted function.
pub unsafe extern "C" fn tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let f = resolve(data);
    enter(f, th, self_, argc, argv, blk, data)
}

#[inline]
unsafe fn enter(f: &'static IFunc, th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    poll_jit();
    let c = f.compiled.load(Relaxed);
    // while tracing, calls that reach the trampoline are interpreted
    if c != 0 && !tracing_code() {
        let cf: JdFn = std::mem::transmute(c);
        return cf(th, self_, argc, argv, blk, data);
    }
    if f.rel.load(Relaxed) == REL_STUB {
        return enter_stub(f, th, self_, argc, argv, blk, data);
    }
    let n = f.calls.load(Relaxed).wrapping_add(1);
    f.calls.store(n, Relaxed);
    if n == call_threshold() && promote(f) {
        let cf: JdFn = std::mem::transmute(f.compiled.load(Relaxed));
        return cf(th, self_, argc, argv, blk, data);
    }
    if f.rel.load(Relaxed) != REL_NEVER {
        return enter_once(f, th, self_, argc, argv, blk, data);
    }
    if n == baseline::threshold() {
        baseline::compile(f);
    }
    run_code(f, th, self_, argc, argv, blk, data)
}

// Run-once bodies (cg17): top-level code, eval entries and class bodies
// normally run once, and their decoded ops (+ baseline code) are dead
// afterwards (Rails smoke: 18.8 of 27.8 MB of ops). When the last activation
// returns their `Code` is freed; a later entry (a class body in a loop or a
// method) decodes again and the function is never released after that.
const REL_NEVER: u8 = 0;
const REL_ONCE: u8 = 1;
const REL_RELEASED: u8 = 2;
/// Serialises entry/exit bookkeeping of run-once bodies with the release.
static REL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[inline(never)]
unsafe fn enter_once(f: &'static IFunc, th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    {
        let _g = REL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        f.active.fetch_add(1, Relaxed);
        match f.rel.load(Relaxed) {
            REL_RELEASED => f.rel.store(REL_NEVER, Relaxed),
            REL_LAZY => {
                if !restore_lazy(f) {
                    f.active.fetch_sub(1, Relaxed);
                    let m = f.module();
                    let msg = format!(
                        "jdruby: {} ({}:{}) is lowered on its first call, but its source changed or is gone (JDRUBY_LAZY_LOWER=0 lowers everything at load, the default)",
                        m.prog.funcs[f.fi as usize].name, m.prog.file, f.meta.line
                    );
                    return rt::jd_rt_raise(th, rt::exc::exc_new(rt::vm::vm().c.runtime_error, &msg));
                }
            }
            REL_HIR_RELEASED => {
                // the body was released: lower the file again and put the
                // function's body back (cg19); it is never released again
                let m = f.module();
                if let Some(p) = m.relower.get().and_then(|r| r(None)).filter(|p| p.funcs.len() == m.prog.funcs.len()) {
                    let mut p = p;
                    shrink_prog(&mut p);
                    let body = std::mem::take(&mut p.funcs[f.fi as usize].blocks);
                    let nregs = p.funcs[f.fi as usize].nregs;
                    {
                        let _h = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
                        drop(m.prog.replace_body(f.fi as usize, body, nregs));
                    }
                    RELOWERED.fetch_add(1, Relaxed);
                    f.rel.store(REL_NEVER, Relaxed);
                } else {
                // source gone or changed: the entry fails with a Ruby
                // exception (never an abort)
                f.active.fetch_sub(1, Relaxed);
                let msg = format!(
                    "jdruby: run-once body {} ({}:{}) entered again after its HIR was released and its source changed (JDRUBY_RELEASE_HIR=0 keeps it)",
                    m.prog.funcs[f.fi as usize].name, m.prog.file, f.meta.line
                );
                return rt::jd_rt_raise(th, rt::exc::exc_new(rt::vm::vm().c.runtime_error, &msg));
                }
            }
            _ => {}
        }
    }
    let r = run_code(f, th, self_, argc, argv, blk, data);
    let (dead, hir) = {
        let _g = REL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let left = f.active.fetch_sub(1, Relaxed) - 1;
        let st = f.rel.load(Relaxed);
        if left == 0 && (st == REL_ONCE || st == REL_ONCE_HIR) && f.compiled.load(Relaxed) == 0 {
            // cg32: a body that may run again (REL_ONCE) too when the relower
            // is a cache read: a second entry lowers it back once (REL_NEVER)
            let m = f.module();
            let cheap = st == REL_ONCE && m.relower_cached.load(Relaxed) && release_once_cached_on();
            let hir = (st == REL_ONCE_HIR || cheap) && hir_release_on() && m.relower.get().is_some();
            f.rel.store(if hir { REL_HIR_RELEASED } else { REL_RELEASED }, Relaxed);
            // baseline code embeds addresses of these ops: compile again if needed
            f.bl.store(0, Relaxed);
            f.blx.store(0, Relaxed);
            (f.code.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::AcqRel), hir)
        } else {
            (std::ptr::null_mut(), false)
        }
    };
    if !dead.is_null() {
        drop(Box::from_raw(dead));
    }
    if hir {
        release_hir(f);
    }
    r
}

const REL_ONCE_HIR: u8 = 3;
const REL_HIR_RELEASED: u8 = 4;

// ---- lazy defs (cg24) ------------------------------------------------------
//
// A file loaded with `JDRUBY_LAZY_DEF` is lowered with its `def` bodies as
// stubs (`Program::lazy`: parameters and a `nil` body; `REL_STUB`). The first
// call lowers the def's source slice into a program of its own
// (`Module::lazy_hook`, `jdruby_lower::lower_def`), loads it as a module and
// turns the stub `IFunc` into that program's method in place: its meta
// becomes the real one and it runs, decodes and compiles as function
// `entry` of the new module. Method entries, literal-block ops and compiled
// code keep pointing at the stub, which stays the function's identity (the
// new module's own `IFunc` for it is only reached by index from inside that
// module: `Module::alias` maps compiled references to the stub).
const REL_STUB: u8 = 6;

#[cold]
#[inline(never)]
unsafe fn enter_stub(f: &'static IFunc, th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    if let Err(msg) = resolve_stub(f) {
        LAZYDEF_STATS[2].fetch_add(1, Relaxed);
        return rt::jd_rt_raise(th, rt::exc::exc_new(rt::vm::vm().c.runtime_error, &msg));
    }
    enter(f, th, self_, argc, argv, blk, data)
}

/// Lowers stub `f` and makes it the real function (see above).
unsafe fn resolve_stub(f: &'static IFunc) -> Result<(), String> {
    let _g = REL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if f.rel.load(Relaxed) != REL_STUB {
        return Ok(());
    }
    let m = f.module();
    let d = m.prog.lazy_def(f.fi).cloned().ok_or("jdruby: lazy def without a source range")?;
    let name = &m.prog.funcs[f.fi as usize].name;
    let hook = m.lazy_hook.get().ok_or_else(|| format!("jdruby: {name} ({}:{}) is lowered on its first call, but its file has no source (JDRUBY_LAZY_DEF=0 lowers everything at load)", m.prog.file, d.line))?;
    let p = hook(&d).map_err(|e| format!("jdruby: {name} ({}:{}) is lowered on its first call and failed: {e} (JDRUBY_LAZY_DEF=0 lowers everything at load)", m.prog.file, d.line))?;
    let e = p.entry.map(|e| e.0 as usize).ok_or("jdruby: lazy def without entry")?;
    let sub = load_with(p, Some(f), std::ptr::null(), std::ptr::null());
    let _ = sub.refetch.set(Box::new((m as *const Module as usize, d.clone())));
    let real = sub.func(e);
    if lazy_check() {
        let (a, b) = (&f.meta.params, &real.meta.params);
        let names = |x: &FuncMeta| -> Vec<u64> {
            let n = x.params.req + x.params.opt + x.params.post + (x.params.rest_slot >= 0) as u32 + x.params.kw_count + (x.params.kwrest_slot >= 0) as u32 + (x.params.block_slot >= 0) as u32;
            if x.param_names.is_null() { vec![] } else { std::slice::from_raw_parts(x.param_names, n as usize).to_vec() }
        };
        let same = a.req == b.req && a.opt == b.opt && a.post == b.post && a.rest_slot == b.rest_slot && a.kw_count == b.kw_count && a.kw_required == b.kw_required
            && a.kwrest_slot == b.kwrest_slot && a.block_slot == b.block_slot && a.flags == b.flags && f.meta.line == real.meta.line && names(&f.meta) == names(&real.meta)
            && std::mem::discriminant(&f.meta.kind) == std::mem::discriminant(&real.meta.kind);
        if !same {
            eprintln!("jdruby: lazy def check: the stub of {name} ({}:{}) differs from the lowered method (parameters / line)", m.prog.file, d.line);
            std::process::abort();
        }
    }
    let fp = f as *const IFunc as *mut IFunc;
    // SAFETY: Ruby code runs on one OS thread and holds REL_LOCK here; the
    // stub never ran, was never decoded or compiled (REL_STUB), and the
    // compiler thread only reads the addresses of its meta
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*fp).meta), std::ptr::read(&real.meta));
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*fp).module), sub as *const Module);
    std::ptr::write_volatile(std::ptr::addr_of_mut!((*fp).fi), e as u32);
    f.calls.store(real.calls.load(Relaxed), Relaxed);
    LAZYDEF_STATS[1].fetch_add(1, Relaxed);
    f.rel.store(REL_NEVER, std::sync::atomic::Ordering::Release);
    Ok(())
}

/// Replace the HIR of run-once bodies by a stub after they ran (cg17), in
/// modules that can lower their source again (`set_relower`: a re-entered
/// body gets its HIR back from there, cg19). Default on;
/// `JDRUBY_RELEASE_HIR=0` keeps every body.
/// cg32: `JDRUBY_RELEASE_HIR_ONCE=0` keeps the HIR of run-once bodies that
/// may run again (REL_ONCE) even when their module relowers from the cache.
fn release_once_cached_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_RELEASE_HIR_ONCE").as_deref() != Ok("0") && !lazy_lower_on())
}

fn hir_release_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_RELEASE_HIR").as_deref() != Ok("0"))
}

/// Released run-once bodies that were entered again and lowered anew.
pub static RELOWERED: AtomicUsize = AtomicUsize::new(0);

/// Replaces the body of a run-once function that has run (`once_bodies`)
/// with `r0 = nil; return r0` (cg17; Rails smoke: 24.6 MB of 64 MB HIR).
/// Nothing runs it again; the optimisers of later promotions of other
/// functions of the module see a definition-free body there (their
/// unique-definition / attr analyses only lose candidates: every inlined or
/// direct call is guarded at run time). Writes through the shared program
/// under `hir_lock`, which the compiler thread holds while it reads bodies;
/// Ruby threads read only the bodies of functions they decode, never this one.
unsafe fn release_hir(f: &IFunc) {
    use jdruby_ir::Block;
    let m = f.module();
    let _g = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    let r0: jdruby_ir::Reg = 0;
    let stub = vec![Block { insts: vec![Inst::Nil(r0)], term: Term::Return(r0), handler: None }];
    // SAFETY: readers of this body (compiler thread) hold `hir_lock`; Ruby
    // threads decode it only on entry, which `rel == REL_HIR_RELEASED` refuses
    drop(m.prog.replace_body(f.fi as usize, stub, 1));
}

// ---- HIR drop after decoding (cg26) ---------------------------------------
//
// Once a function of a lazy-def module has its interpreter ops, nothing but
// a compile job reads its blocks again (decode reads only its own function;
// the baseline tier translates ops; metas, parameters and env slots stay).
// So the blocks are dropped right after decoding, and `submit` gets them back
// by lowering the def again through the defining module's lazy hook (a
// `.defs` cache read when warm) before the optimisers see the module.
// `JDRUBY_HIR_DROP=0` keeps every body.
/// cg30: name-free `Params` shared across modules (`load_with`).
/// `JDRUBY_PARAMS_SHARE=0` keeps one per function.
static PARAMS_TAB: std::sync::Mutex<Option<std::collections::HashSet<std::sync::Arc<jdruby_ir::Params>>>> = std::sync::Mutex::new(None);
fn params_share_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_PARAMS_SHARE").as_deref() != Ok("0"))
}

fn hir_drop_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_HIR_DROP").as_deref() != Ok("0") && !lazy_check())
}

/// cg32: a file module (not a lazy-def module) whose `relower` reads the
/// validated HIR cache gets dropped bodies back from there.
/// `JDRUBY_HIR_DROP_FILE=0` keeps the HIR of its decoded functions.
fn file_refetch(m: &Module) -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    m.alias.is_none()
        && m.relower_cached.load(Relaxed)
        && m.relower.get().is_some()
        && *T.get_or_init(|| std::env::var("JDRUBY_HIR_DROP_FILE").as_deref() != Ok("0") && !lazy_lower_on())
}

/// Bodies dropped / modules whose bodies were lowered again / refetch failures.
pub static HIR_DROP_STATS: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];

fn drop_hir(f: &IFunc) {
    let m = f.module();
    if !hir_drop_on() || !(m.refetch.get().is_some() && m.alias.is_some() || file_refetch(m)) || m.is_deopt() || f.rel.load(Relaxed) != REL_NEVER {
        return;
    }
    let _g = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    if m.jitted.load(std::sync::atomic::Ordering::SeqCst) || m.prog.funcs[f.fi as usize].blocks.is_empty() {
        return;
    }
    m.hir_dropped.store(true, std::sync::atomic::Ordering::SeqCst);
    let nregs = m.prog.funcs[f.fi as usize].nregs;
    // SAFETY: under hir_lock (the compiler thread reads bodies under it and
    // never one of a module that is not `jitted`); this function's ops exist,
    // so no Ruby thread decodes it again
    drop(unsafe { m.prog.replace_body(f.fi as usize, vec![], nregs) });
    HIR_DROP_STATS[0].fetch_add(1, Relaxed);
}

// ---- symbol names drop (cg29) ---------------------------------------------
//
// A module's `prog.symbols` (its symbol names as Strings, 3.4 MB on the Rails
// server) is only read by decode (`Inst::Send` names: read from the interned
// `m.syms` instead) and by compile jobs: it is emptied at load and rebuilt
// from `m.syms` before a module's first compile job. Not with lazy lowering
// (its partial relowers reuse the names). `JDRUBY_SYM_DROP=0` keeps them.
fn sym_drop_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_SYM_DROP").as_deref() != Ok("0") && !lazy_lower_on() && !lazy_check())
}

/// Gives `m` its symbol names back (see above). `m.jitted` is set: the
/// compiler thread reads `m.prog` only from here on.
fn restore_syms(m: &'static Module) {
    if !m.syms_dropped.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let _r = REL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _h = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    if !m.syms_dropped.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let v: Vec<String> = m.syms.iter().map(|&s| rt::sym::sym_str(s).to_string()).collect();
    // SAFETY: under hir_lock; no compile of this module ran before (the
    // flag is cleared only here) and nothing else reads `symbols` meanwhile
    drop(unsafe { m.prog.replace_symbols(v) });
    m.syms_dropped.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Puts back the bodies `drop_hir` dropped in `m` (false: they cannot be
/// lowered again; the module is not compiled). `m.jitted` is set: nothing
/// is dropped from here on.
fn restore_dropped(m: &'static Module) -> bool {
    if !m.hir_dropped.load(std::sync::atomic::Ordering::SeqCst) {
        return true;
    }
    let _r = REL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !m.hir_dropped.load(std::sync::atomic::Ordering::SeqCst) {
        return true;
    }
    let p = if m.alias.is_none() && m.refetch.get().is_none() {
        // cg32 file module: its relower reads the validated HIR cache
        m.relower.get().and_then(|r| r(None))
    } else {
        m.refetch.get().and_then(|b| { let (pm, d) = &**b;
            // SAFETY: modules are leaked, never freed
            let pm = unsafe { &*(*pm as *const Module) };
            pm.lazy_hook.get().and_then(|h| h(d).ok())
        })
    };
    // the same program: same shape, and every body still here has the
    // same register count (a changed source is a miss, never a mixed module;
    // a released run-once body holds a 1-block stand-in: `release_hir`)
    let kept = |i: usize, a: &jdruby_ir::Function, b: &jdruby_ir::Function| {
        b.blocks.is_empty() || m.func_opt(i).is_some_and(|g| g.rel.load(Relaxed) == REL_HIR_RELEASED) || a.nregs == b.nregs && a.blocks.len() == b.blocks.len()
    };
    let same = |p: &Program| {
        p.funcs.len() == m.prog.funcs.len()
            && p.strings.len() == m.prog.strings.len()
            && p.symbols.len() == m.syms.len()
            && p.funcs.iter().zip(m.prog.funcs.iter()).enumerate().all(|(i, (a, b))| kept(i, a, b))
    };
    if std::env::var_os("JDRUBY_HIR_DROP_LOG").is_some() && !p.as_ref().is_some_and(&same) {
        let why = match &p {
            None => "no program".to_string(),
            Some(p) => format!(
                "funcs {}/{} strings {}/{} symbols {}/{} first body diff {:?}",
                p.funcs.len(), m.prog.funcs.len(), p.strings.len(), m.prog.strings.len(), p.symbols.len(), m.syms.len(),
                p.funcs.iter().zip(m.prog.funcs.iter()).enumerate().position(|(i, (a, b))| !kept(i, a, b))
            ),
        };
        eprintln!("jdruby hir_drop: refetch of {} (alias {}) failed: {why}", m.prog.file, m.alias.is_some());
    }
    let Some(mut p) = p.filter(|p| same(p)) else {
        HIR_DROP_STATS[2].fetch_add(1, Relaxed);
        return false;
    };
    shrink_prog(&mut p);
    let _h = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    for fi in 0..p.funcs.len() {
        if m.prog.funcs[fi].blocks.is_empty() && !p.funcs[fi].blocks.is_empty() {
            let body = std::mem::take(&mut p.funcs[fi].blocks);
            // SAFETY: under hir_lock; the module is jitted, so no compile of
            // it ran before and none reads it until this returns
            drop(unsafe { m.prog.replace_body(fi, body, p.funcs[fi].nregs) });
        }
    }
    m.hir_dropped.store(false, std::sync::atomic::Ordering::SeqCst);
    HIR_DROP_STATS[1].fetch_add(1, Relaxed);
    true
}

/// Gives the lazy-def stubs of `m` whose body `load_with` dropped their
/// `r = nil; return r` body back (before the optimisers read the module).
fn restore_stubs(m: &'static Module) {
    if m.prog.lazy.is_empty() {
        return;
    }
    use jdruby_ir::Block;
    let _h = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    for fi in 0..m.prog.funcs.len() {
        if m.prog.is_lazy_stub(fi as u32) && m.prog.funcs[fi].blocks.is_empty() {
            let r = m.prog.funcs[fi].nregs;
            let stub = vec![Block { insts: vec![Inst::Nil(r)], term: Term::Return(r), handler: None }];
            // SAFETY: under hir_lock; a stub is never decoded (REL_STUB:
            // it is resolved first) and the module is not compiled yet
            drop(unsafe { m.prog.replace_body(fi, stub, r + 1) });
        }
    }
}

// ---- lazy lowering (cg22) -------------------------------------------------
//
// A loaded file is lowered completely (syntax errors and warnings are
// reported exactly as before), then the HIR of every method body, and of
// blocks / lambdas nested in a method, that has not run yet is dropped
// (`release_lazy`): only its meta stays (name, line, parameters, env slot
// names: `Method#parameters`, `source_location`, arity, binding locals).
// The first entry lowers the file again through the module's relower (the
// same source, checked by hash; embedded files come from the VFS) and puts
// that function's body back (`restore_lazy`); the relowered program is kept
// in a small LRU (`JDRUBY_LAZY_CACHE`, 8 files) so that a burst of first calls into one file lowers
// it once. A compile job (LLVM, OSR) needs every body of its module (the
// whole-module optimiser inlines across functions and is built once):
// `restore_all_lazy` before submitting. Opt-in for now: `JDRUBY_LAZY_LOWER=1`
// (2 = whole-file restores); see the cg22 report for why it is not default.
const REL_LAZY: u8 = 5;

fn lazy_lower_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| matches!(std::env::var("JDRUBY_LAZY_LOWER").as_deref(), Ok("1") | Ok("2")))
}

/// (module address, relowered program whose bodies are taken one by one).
static LAZY_CACHE: std::sync::Mutex<Vec<(usize, Program)>> = std::sync::Mutex::new(Vec::new());
/// Bodies dropped at load / put back on first call / file relowers for that.
pub static LAZY_STATS: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];

/// Drops the HIR of the not yet run method bodies of `m` (see above). Only
/// for modules with a relower (`set_relower`), never in a deopt module.
///
/// The drop is deferred by `JDRUBY_LAZY_WINDOW` (default 256) later loads:
/// methods a file calls while it (and the files right after it) load keep
/// their HIR, so boot does not lower them twice; what has not run by then
/// is dropped. Ruby code runs on one OS thread (sched.rs green threads), and
/// this runs on it: no function of `m` is being decoded meanwhile.
pub fn release_lazy(m: &'static Module) {
    if !lazy_lower_on() || m.relower.get().is_none() || m.is_deopt() || rt::entry::COVERAGE_ON.load(Relaxed) {
        return;
    }
    static WINDOW: OnceLock<usize> = OnceLock::new();
    static QUEUE: std::sync::Mutex<std::collections::VecDeque<usize>> = std::sync::Mutex::new(std::collections::VecDeque::new());
    let w = *WINDOW.get_or_init(|| std::env::var("JDRUBY_LAZY_WINDOW").ok().and_then(|v| v.parse().ok()).unwrap_or(256));
    let old = {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(m as *const Module as usize);
        if q.len() > w { q.pop_front() } else { None }
    };
    if let Some(o) = old {
        // SAFETY: modules are leaked, never freed
        release_lazy_now(unsafe { &*(o as *const Module) });
    }
}

fn release_lazy_now(m: &'static Module) {
    if m.jitted.load(Relaxed) {
        return;
    }
    let p = &m.prog;
    let n = p.funcs.len();
    // in a method: the function is a method or nested (transitively) in one
    let mut in_method = vec![false; n];
    for fi in 0..n {
        let mut cur = Some(jdruby_ir::FuncId(fi as u32));
        while let Some(c) = cur {
            let pf = &p.funcs[c.0 as usize];
            if pf.kind == FuncKind::Method {
                in_method[fi] = true;
                break;
            }
            if !matches!(pf.kind, FuncKind::Block | FuncKind::Lambda) {
                break;
            }
            cur = pf.parent;
        }
    }
    let _h = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = 0;
    for f in m.funcs_iter() {
        let fi = f.fi as usize;
        if !in_method[fi] || f.rel.load(Relaxed) != REL_NEVER || !f.code.load(std::sync::atomic::Ordering::Acquire).is_null() || p.funcs[fi].blocks.is_empty() {
            continue;
        }
        f.rel.store(REL_LAZY, Relaxed);
        // SAFETY: under hir_lock; nothing decoded this function yet
        drop(unsafe { p.replace_body(fi, vec![], 0) });
        k += 1;
    }
    LAZY_STATS[0].fetch_add(k, Relaxed);
}

/// Puts the body of lazy function `f` back (false: the source changed or
/// is gone). Caller holds `REL_LOCK`.
fn restore_lazy(f: &IFunc) -> bool {
    let m = f.module();
    let fi = f.fi as usize;
    let key = m as *const Module as usize;
    let mut c = LAZY_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if f.rel.load(Relaxed) != REL_LAZY {
        return true;
    }
    let i = match c.iter().position(|(k, p)| *k == key && !p.funcs[fi].blocks.is_empty()) {
        Some(i) => i,
        None => {
            // only the method bodies on the way to `fi` (cg22 partial relower;
            // whole-file mode and modules without spans lower everything)
            let part: Option<Partial> = (lazy_partial() && !lazy_whole_file() && !m.prog.def_spans.is_empty()).then(|| {
                let mut want = vec![];
                let mut cur = Some(jdruby_ir::FuncId(f.fi));
                while let Some(x) = cur {
                    want.push(x.0);
                    cur = m.prog.funcs[x.0 as usize].parent;
                }
                std::sync::Arc::new((m.prog.symbols.clone(), m.prog.def_spans.clone(), want))
            });
            let Some(mut p) = m
                .relower
                .get()
                .and_then(|r| r(part.clone()))
                .filter(|p| p.funcs.len() == m.prog.funcs.len() && p.strings.len() == m.prog.strings.len() && p.symbols.len() == m.syms.len())
            else {
                return false;
            };
            if part.is_some() && lazy_check() {
                // JDRUBY_LAZY_CHECK=1: the partial body equals the full one
                let full = m.relower.get().and_then(|r| r(None));
                let ok = full.as_ref().is_some_and(|q| format!("{:?}", q.funcs[fi].blocks) == format!("{:?}", p.funcs[fi].blocks));
                if !ok {
                    eprintln!("jdruby: lazy lowering: partial relower of {} ({}:{}) differs from the full one", m.prog.funcs[fi].name, m.prog.file, f.meta.line);
                    std::process::abort();
                }
            }
            shrink_prog(&mut p);
            LAZY_STATS[2].fetch_add(1, Relaxed);
            c.retain(|(k, _)| *k != key);
            if c.len() >= lazy_cache_cap() {
                c.remove(0);
            }
            c.push((key, p));
            c.len() - 1
        }
    };
    // most recently used last
    let e = c.remove(i);
    c.push(e);
    let p = &mut c.last_mut().unwrap().1;
    // whole-file mode: every lazy body of the module comes back at once
    let all = lazy_whole_file();
    let mut left = false;
    let _h = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    for g in m.funcs_iter() {
        if g.rel.load(Relaxed) != REL_LAZY {
            continue;
        }
        let gi = g.fi as usize;
        if gi != fi && (!all || p.funcs[gi].blocks.is_empty()) {
            left = true;
            continue;
        }
        let body = std::mem::take(&mut p.funcs[gi].blocks);
        let nregs = p.funcs[gi].nregs;
        // SAFETY: under hir_lock; the function is not decoded (lazy)
        drop(unsafe { m.prog.replace_body(gi, body, nregs) });
        g.rel.store(REL_NEVER, Relaxed);
        LAZY_STATS[1].fetch_add(1, Relaxed);
    }
    // the last lazy body of the module: the cached program is dead
    if !left {
        c.pop();
    }
    true
}

/// Relowered programs kept for the next first calls (`JDRUBY_LAZY_CACHE`,
/// default 8 files).
fn lazy_cache_cap() -> usize {
    static T: OnceLock<usize> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LAZY_CACHE").ok().and_then(|v| v.parse().ok()).unwrap_or(8).max(1))
}

/// `JDRUBY_LAZY_PARTIAL=1`: relower only the needed method (skipping the
/// other `def` bodies). Off by default: measured slower on Rails boot (1288
/// partial vs 475 whole-file relowers, boot 1.38 vs 1.19 s, window 64): the
/// per-relower fixed cost (read, hash, parse, scope analysis, class bodies)
/// dominates, and a whole-file relower also serves the file's next calls.
fn lazy_partial() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LAZY_PARTIAL").as_deref() == Ok("1"))
}

fn lazy_check() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LAZY_CHECK").as_deref() == Ok("1"))
}

/// `JDRUBY_LAZY_LOWER=2`: the first call into a file restores all of it.
fn lazy_whole_file() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LAZY_LOWER").as_deref() == Ok("2"))
}

/// Every lazy body of `m` back (before a compile job reads the module).
fn restore_all_lazy(m: &'static Module) -> bool {
    if !m.funcs_iter().any(|x| x.rel.load(Relaxed) == REL_LAZY) {
        return true;
    }
    let _g = REL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for f in m.funcs_iter() {
        if f.rel.load(Relaxed) == REL_LAZY && !restore_lazy(f) {
            // source gone: the body stays empty; entering it raises. The
            // optimisers must not see an empty body as code, so no compile.
            return false;
        }
    }
    true
}

/// Functions that run at most once per load of their program: the entry
/// (top level / eval) and class bodies defined, outside any loop or retry,
/// by a run-once function. Their HIR is dead after they return.
fn once_bodies(p: &Program) -> Vec<bool> {
    let n = p.funcs.len();
    // (defining function, number of defining instructions, any in a cycle)
    let mut def: Vec<(usize, u32, bool)> = vec![(usize::MAX, 0, false); n];
    for (pi, pf) in p.funcs.iter().enumerate() {
        for (bi, b) in pf.blocks.iter().enumerate() {
            for i in &b.insts {
                let body = match i {
                    Inst::DefClass { body, .. } | Inst::DefModule { body, .. } | Inst::SingletonClass { body, .. } => body.0 as usize,
                    _ => continue,
                };
                let c = on_cycle(pf, bi);
                let d = &mut def[body];
                *d = (pi, d.1 + 1, d.2 || c);
            }
        }
    }
    let entry = p.entry.map(|e| e.0 as usize);
    let mut memo: Vec<Option<bool>> = vec![None; n];
    fn once(fi: usize, p: &Program, entry: Option<usize>, def: &[(usize, u32, bool)], memo: &mut [Option<bool>], depth: u32) -> bool {
        if let Some(x) = memo[fi] {
            return x;
        }
        let f = &p.funcs[fi];
        let r = if Some(fi) == entry {
            matches!(f.kind, FuncKind::Top | FuncKind::Eval)
        } else if f.kind == FuncKind::ClassBody && depth < 64 {
            let (pi, cnt, cyc) = def[fi];
            pi != usize::MAX && cnt == 1 && !cyc && f.parent.map(|x| x.0 as usize) == Some(pi) && once(pi, p, entry, def, memo, depth + 1)
        } else {
            false
        };
        memo[fi] = Some(r);
        r
    }
    (0..n).map(|fi| once(fi, p, entry, &def, &mut memo, 0)).collect()
}

/// Block `s` of `f` is on a cycle of its control flow (jumps, branches and
/// exception-handler edges: `retry` loops back through a handler).
fn on_cycle(f: &jdruby_ir::Function, s: usize) -> bool {
    let n = f.blocks.len();
    let succ = |b: usize| -> Vec<usize> {
        let blk = &f.blocks[b];
        let mut v: Vec<usize> = match &blk.term {
            Term::Jump(t) => vec![t.0 as usize],
            Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => vec![then.0 as usize, els.0 as usize],
            _ => vec![],
        };
        if let Some(h) = blk.handler {
            v.push(h.0 as usize);
        }
        v
    };
    let mut seen = vec![false; n];
    let mut st = succ(s);
    while let Some(b) = st.pop() {
        if b >= n || seen[b] {
            continue;
        }
        if b == s {
            return true;
        }
        seen[b] = true;
        st.extend(succ(b));
    }
    false
}

#[inline(always)]
unsafe fn run_code(f: &'static IFunc, th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let code = f.code();
    let n = code.nslots + code.senv;
    if n <= 16 {
        run_n::<16>(f, code, th, self_, argc, argv, blk, data)
    } else if n <= 64 {
        run_n::<64>(f, code, th, self_, argc, argv, blk, data)
    } else if n <= 256 {
        run_n::<256>(f, code, th, self_, argc, argv, blk, data)
    } else if n <= 1024 {
        run_n::<1024>(f, code, th, self_, argc, argv, blk, data)
    } else if n <= 4096 {
        run_n::<4096>(f, code, th, self_, argc, argv, blk, data)
    } else if n <= 16384 {
        run_n::<16384>(f, code, th, self_, argc, argv, blk, data)
    } else if n <= 65536 {
        run_n::<65536>(f, code, th, self_, argc, argv, blk, data)
    } else if n <= 262144 {
        // huge generated bodies (array literals of 200k+ elements, e.g.
        // Ragel parser tables): 2 MB of registers on the stack
        run_n::<262144>(f, code, th, self_, argc, argv, blk, data)
    } else {
        eprintln!("jdruby: function with {n} registers is too large for the interpreter");
        std::process::abort()
    }
}

#[inline(never)]
unsafe fn run_n<const N: usize>(
    f: &'static IFunc,
    code: &Code,
    th: *mut ThreadHead,
    self_: Value,
    argc: usize,
    argv: *const Value,
    blk: Value,
    data: Value,
) -> Value {
    let mut a: [std::mem::MaybeUninit<Value>; N] = [const { std::mem::MaybeUninit::uninit() }; N];
    for x in a.iter_mut().take(code.nslots) {
        x.write(NIL);
    }
    let regs = a.as_mut_ptr() as *mut Value;
    let r = exec(f, code, regs, th, self_, argc, argv, blk, data);
    // (yj5: clearing the registers here on exit cost +22% on tier-0
    // method_call.rb, quiet lane 3 rounds: not done)
    // keep the register array alive (and on the stack) until here
    std::hint::black_box(&a);
    r
}

// ---- the compiler thread ---------------------------------------------------
//
// Compilation runs on one background thread so the interpreter keeps going
// meanwhile. It is safe with the GC and the runtime because that thread only
// reads the (immutable after `load`) `Program`, the meta addresses as
// integers and its own LLVM state: it holds no Ruby values, allocates nothing
// on the Ruby heap and calls no runtime entry point. The module init of the
// compiled code (which interns symbols) runs back on a Ruby thread in
// `drain`, called at function entry and on loop back edges.

struct Job {
    f: *const IFunc,
    osr: Option<u32>,
    /// Recompile replacing the installed code, without the typed
    /// speculations at `ban` (function, block, instruction of `opt`).
    nospec: bool,
    ban: Vec<(u32, u32, u32)>,
    t0: std::time::Instant,
}
unsafe impl Send for Job {}
struct Done {
    job: Job,
    r: Result<Finish, String>,
}
static PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DONE: std::sync::Mutex<Vec<Done>> = std::sync::Mutex::new(Vec::new());
/// The compiler thread's job channel and the process it was started in: a
/// forked child has no compiler thread (fork copies only the calling
/// thread), so `submit` starts a new one there.
static QUEUE: std::sync::Mutex<Option<(u32, std::sync::mpsc::Sender<Job>)>> = std::sync::Mutex::new(None);
/// Set by the fork prepare handler: the compiler thread starts no job and
/// `fork` waits for the running one (`BUSY`), so the child inherits no lock
/// held inside LLVM, the allocator or `DONE` by a thread it does not have.
static FORKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
extern "C" fn fork_prepare() {
    use std::sync::atomic::Ordering::SeqCst;
    FORKING.store(true, SeqCst);
    while BUSY.load(SeqCst) {
        std::thread::yield_now();
    }
}
extern "C" fn fork_after() {
    FORKING.store(false, std::sync::atomic::Ordering::SeqCst);
}
fn atfork_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        extern "C" {
            fn pthread_atfork(p: Option<extern "C" fn()>, a: Option<extern "C" fn()>, c: Option<extern "C" fn()>) -> i32;
        }
        unsafe { pthread_atfork(Some(fork_prepare), Some(fork_after), Some(fork_after)) };
    });
}
const OSR_PENDING: usize = 1;
static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Methods ever given compiled code (`IFunc` addresses; they are leaked).
static PROMOTED: std::sync::Mutex<std::collections::BTreeSet<usize>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
/// Tracing is on: the method entries of promoted methods point at the
/// trampoline, which interprets while tracing (so events fire).
static TRAMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[path = "eager_trace.rs"]
mod eager_trace;
pub use eager_trace::{jd_interp_trace_enter, jd_interp_trace_event, jd_interp_trace_mask, register_eager};

/// TracePoint/Coverage switched on (`on`) or off (runtime trace hook):
/// compiled methods fire no events, so while tracing their method entries
/// go back to the interpreter; when tracing ends they get their code again.
/// (Frames already running compiled code finish there.)
pub fn trace_changed(on: bool) {
    // only events the interpreter fires itself need interpreted code (cg25)
    let on = on && tracing_code();
    eager_trace::MASK.store(if on { rt::TRACE_MASK.load(Relaxed) } else { 0 }, Relaxed);
    if TRAMPED.swap(on, Relaxed) == on {
        return;
    }
    if on {
        // cg25: compiled units that inlined or call their callees directly
        // would not reach the trampoline: invalidate them (they deopt into
        // the interpreter at their next guard)
        rt::assume::all_changed();
    }
    let fs: Vec<usize> = PROMOTED.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
    for p in fs {
        let f = unsafe { &*(p as *const IFunc) };
        let c = f.compiled.load(Relaxed);
        if c == 0 {
            continue;
        }
        let code: JdFn = unsafe { std::mem::transmute::<usize, JdFn>(c) };
        if on {
            rt::me_replace_code(&f.meta, code, tramp as JdFn);
        } else {
            rt::me_replace_code(&f.meta, tramp as JdFn, code);
        }
    }
}

/// Process exit: no new compilations start. Returns true when one is still
/// running on the compiler thread: the caller must then leave with `_exit`
/// (after flushing), because `exit` would run LLVM's static destructors
/// under the compiling thread.
pub fn quiesce() -> bool {
    STOP.store(true, std::sync::atomic::Ordering::SeqCst);
    BUSY.load(std::sync::atomic::Ordering::SeqCst)
}

fn jit_sync() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var_os("JDRUBY_JIT_SYNC").is_some())
}

/// Compiler-thread side of a job.
fn compile_job(j: &Job) -> Result<Finish, String> {
    let h = HOOKS.get().ok_or("no JIT hooks")?;
    let f = unsafe { &*j.f };
    let m = f.module();
    // cg32: `submit` made every compact stub's IFunc (`stubs_all`)
    let addrs: Vec<(usize, u64)> = (0..m.nfuncs())
        .map(|k| (k, m.func(k)))
        .map(|(k, x)| match m.alias {
            // a lazy def's method is known by its stub (cg24)
            Some((e, a)) if e as usize == k => (k, a as u64),
            _ => (k, &x.meta as *const FuncMeta as u64),
        })
        .collect();
    // the optimisers read every body of m.prog: no run-once body is
    // released meanwhile (`release_hir`)
    let _hir = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    // OSR enters a block of the interpreted (unoptimised) function: its
    // registers and blocks must be the interpreter's.
    if j.osr.is_some() {
        let prog = (h.optimize_osr)(&m.prog, f.fi as usize);
        return (h.compile)(&prog, f.fi as usize, j.osr.map(|b| (b as usize, m.prog.funcs[f.fi as usize].nregs)), &addrs, &[]);
    }
    let prog: &Program = m.jit().opt.get_or_init(|| Box::new((h.optimize)(&m.prog)));
    (h.compile)(prog, f.fi as usize, None, &addrs, &j.ban)
}

/// Baseline tier totals: `(functions, compile ns, code bytes, mapped bytes)`.
pub fn baseline_stats() -> (usize, usize, usize, usize) {
    baseline::stats()
}

const IDLE_MS: u64 = 150;
static IDLE_HOOK: OnceLock<fn()> = OnceLock::new();
/// Called on the compiler thread when it has been idle for a while after
/// compiling (not while a compile runs).
pub fn set_idle_hook(h: fn()) {
    let _ = IDLE_HOOK.set(h);
}

fn submit(job: Job) {
    // the optimisers read every body of the module (lazy lowering, cg22)
    let jm = unsafe { &*job.f }.module();
    jm.jitted.store(true, std::sync::atomic::Ordering::SeqCst);
    jm.stubs_all();
    restore_syms(jm);
    if !restore_dropped(jm) {
        return;
    }
    restore_stubs(jm);
    if !restore_all_lazy(jm) {
        return;
    }
    if jit_sync() {
        let r = compile_job(&job);
        DONE.lock().unwrap().push(Done { job, r });
        PENDING.store(true, Relaxed);
        drain();
        return;
    }
    let pid = std::process::id();
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if q.as_ref().map(|x| x.0) != Some(pid) {
        // first job of this process (or of a forked child: the parent's
        // queued jobs are lost there; those functions stay interpreted)
        use std::sync::atomic::Ordering::SeqCst;
        atfork_once();
        BUSY.store(false, SeqCst);
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("jdruby-jit".into())
            .stack_size(64 << 20)
            .spawn(move || {
                // after IDLE_MS without a job, the idle hook runs once
                // (the driver gives LLVM's code pages back: -46 MB RSS)
                let mut worked = false;
                loop {
                    let job = match rx.recv_timeout(std::time::Duration::from_millis(IDLE_MS)) {
                        Ok(j) => j,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if std::mem::take(&mut worked) && !STOP.load(SeqCst) {
                                if let Some(h) = IDLE_HOOK.get() {
                                    h();
                                }
                            }
                            continue;
                        }
                        Err(_) => break,
                    };
                    worked = true;
                    loop {
                        BUSY.store(true, SeqCst);
                        if !FORKING.load(SeqCst) {
                            break;
                        }
                        BUSY.store(false, SeqCst);
                        while FORKING.load(SeqCst) {
                            std::thread::yield_now();
                        }
                    }
                    if STOP.load(SeqCst) {
                        BUSY.store(false, SeqCst);
                        break;
                    }
                    let r = compile_job(&job);
                    DONE.lock().unwrap().push(Done { job, r });
                    BUSY.store(false, SeqCst);
                    PENDING.store(true, std::sync::atomic::Ordering::Release);
                }
            })
            .expect("jit thread");
        *q = Some((pid, tx));
    }
    let _ = q.as_ref().unwrap().1.send(job);
    drop(q);
    if std::env::var_os("JDRUBY_JIT_WAIT").is_some() {
        while !PENDING.load(std::sync::atomic::Ordering::Acquire) {
            std::thread::yield_now();
        }
    }
}

/// `JDRUBY_LAZY_INSTALL=0`: a tier-2 install rewrites the function's method
/// entries by walking the heap (old). Default: entries still on the
/// trampoline get the code when a call cache refills (yj3: the walk cost
/// ~0.25 ms per Rails request while compiles were still landing).
fn lazy_install() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| {
        let on = std::env::var("JDRUBY_LAZY_INSTALL").map_or(true, |v| v != "0");
        if on {
            rt::set_code_hook(lazy_code_hook);
        }
        on
    })
}
/// Code for a `Compiled` method entry when a call cache refills: the
/// promoted code of its interpreted function if the entry is still on the
/// trampoline (0 = leave the entry alone).
fn lazy_code_hook(me: Value) -> usize {
    let m = rt::rme(me);
    if m.func as usize != tramp as usize || TRAMPED.load(Relaxed) {
        return 0;
    }
    if m.meta_raw as usize & 1 != 0 {
        return 0; // cg32: a compact stub with no IFunc yet has no code
    }
    let f = m.meta() as *const IFunc;
    // FuncMeta is the first field of IFunc (resolve() reads it the same way)
    if f.is_null() || unsafe { (*f).magic } != MAGIC {
        return 0;
    }
    unsafe { (*f).compiled.load(Relaxed) }
}

/// Installs finished compilations (runs their module init here).
#[inline]
fn poll_jit() {
    if PENDING.load(Relaxed) {
        drain();
    }
}
#[inline(never)]
fn drain() {
    PENDING.store(false, Relaxed);
    let done = std::mem::take(&mut *DONE.lock().unwrap());
    for d in done {
        let f = unsafe { &*d.job.f };
        let m = f.module();
        let name = &m.prog.funcs[f.fi as usize].name;
        match d.r {
            Ok(fin) => {
                let (fa, oa) = fin();
                rt::cpx::tier2_installed();
                let is_method = m.prog.funcs[f.fi as usize].kind == FuncKind::Method;
                if is_method {
                    PROMOTED.lock().unwrap_or_else(|e| e.into_inner()).insert(f as *const IFunc as usize);
                }
                // while tracing, method entries stay on the trampoline
                // (`trace_changed` installs the code when tracing ends)
                let is_method = is_method && !TRAMPED.load(Relaxed);
                if d.job.nospec {
                    let old = f.compiled.swap(fa, Relaxed);
                    f.deopts.store(0, Relaxed);
                    if is_method {
                        let from: JdFn = if old == 0 { tramp as JdFn } else { unsafe { std::mem::transmute::<usize, JdFn>(old) } };
                        rt::me_replace_code(&f.meta, from, unsafe { std::mem::transmute::<usize, JdFn>(fa) });
                    }
                } else if f.compiled.load(Relaxed) == 0 {
                    f.compiled.store(fa, Relaxed);
                    // method entries of f call the compiled code directly
                    // from now on (call caches refill: the serial is bumped)
                    if is_method {
                        if lazy_install() {
                            // entries get the code when a call cache refills
                            // (lazy_code_hook); no heap walk
                            rt::code_bump();
                        } else {
                            rt::me_replace_code(&f.meta, tramp as JdFn, unsafe { std::mem::transmute::<usize, JdFn>(fa) });
                        }
                    }
                }
                if let Some(bb) = d.job.osr {
                    let tab = unsafe { f.osr_tab() };
                    if let Some(e) = tab.iter_mut().find(|e| e.0 == bb) {
                        e.1 = oa;
                    }
                }
                if tier_log() {
                    eprintln!(
                        "jdruby tier: compiled {name} ({}:{}){} after {} calls, {} back edges, {:.1} ms",
                        m.prog.file,
                        m.prog.funcs[f.fi as usize].line,
                        d.job.osr.map(|b| format!(" with loop entry bb{b}")).unwrap_or_default(),
                        f.calls.load(Relaxed),
                        f.loops.load(Relaxed),
                        d.job.t0.elapsed().as_secs_f64() * 1e3
                    );
                }
            }
            Err(e) => {
                if let Some(bb) = d.job.osr {
                    let tab = unsafe { f.osr_tab() };
                    if let Some(e) = tab.iter_mut().find(|e| e.0 == bb) {
                        e.1 = 0;
                    }
                }
                if tier_log() {
                    eprintln!("jdruby tier: compile of {name} failed: {e}");
                }
            }
        }
    }
}

/// yj2: promote() refusals by reason (tier/hooks, tracing, deopt module, tried).
static PROMO_REJ: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
/// Requests compilation of `f` (once). True when compiled code is installed
/// already (synchronous mode).
fn promote(f: &'static IFunc) -> bool {
    // no promotion while tracing (TracePoint): compiled code fires no events
    let rej = if cur_tier() != 1 || HOOKS.get().is_none() {
        0
    } else if tracing_code() || coverage::measuring(f.module()) {
        1
    } else if f.module().is_deopt() {
        2
    } else if f.tried.swap(1, Relaxed) != 0 {
        3
    } else {
        4
    };
    if rej < 4 {
        PROMO_REJ[rej].fetch_add(1, Relaxed);
        return false;
    }
    submit(Job { f, osr: None, nospec: false, ban: vec![], t0: std::time::Instant::now() });
    f.compiled.load(Relaxed) != 0
}

// ---------------------------------------------------------------------------
// the interpreter loop

static REDEF: OnceLock<usize> = OnceLock::new();
#[inline]
fn redef() -> u32 {
    let p = *REDEF.get_or_init(|| unsafe { rt::jd_rt_redef_flags(std::ptr::null_mut()) as usize });
    unsafe { *(p as *const u32) }
}
static SERIAL: OnceLock<usize> = OnceLock::new();
#[inline]
fn method_serial() -> u64 {
    let p = *SERIAL.get_or_init(|| unsafe { rt::jd_rt_method_serial(std::ptr::null_mut()) as usize });
    unsafe { std::ptr::read_volatile(p as *const u64) }
}
#[inline]
fn const_serial() -> u64 {
    unsafe { std::ptr::read_volatile(&rt::vm().const_serial as *const u64) }
}

#[inline]
fn fix2(a: Value, b: Value) -> bool {
    a.0 & b.0 & FIXNUM_FLAG != 0
}
#[inline]
fn flo2(a: Value, b: Value) -> bool {
    a.is_flonum() && b.is_flonum()
}

unsafe fn float_val(th: *mut ThreadHead, d: f64) -> Value {
    match Value::flonum(d) {
        Some(v) => v,
        None => rt::jd_rt_float_new(th, d),
    }
}

#[inline]
unsafe fn binop(th: *mut ThreadHead, k: BinK, a: Value, b: Value) -> Value {
    if fix2(a, b) {
        let fl = redef();
        let (x, y) = (a.as_fixnum(), b.as_fixnum());
        if fl & REDEF_INT_ARITH == 0 {
            match k {
                BinK::Add => {
                    let r = x + y; // fixnums are 63-bit: no i64 overflow
                    if Value::fixable(r) {
                        return Value::fixnum(r);
                    }
                }
                BinK::Sub => {
                    let r = x - y;
                    if Value::fixable(r) {
                        return Value::fixnum(r);
                    }
                }
                BinK::Mul => {
                    if let Some(r) = x.checked_mul(y) {
                        if Value::fixable(r) {
                            return Value::fixnum(r);
                        }
                    }
                }
                BinK::Div if y != 0 => {
                    let mut q = x / y;
                    if x % y != 0 && ((x < 0) != (y < 0)) {
                        q -= 1;
                    }
                    if Value::fixable(q) {
                        return Value::fixnum(q);
                    }
                }
                BinK::Mod if y != 0 => {
                    let mut r = x % y;
                    if r != 0 && ((r < 0) != (y < 0)) {
                        r += y;
                    }
                    return Value::fixnum(r);
                }
                _ => {}
            }
        }
        if fl & REDEF_INT_CMP == 0 {
            match k {
                BinK::Lt => return Value::from_bool(x < y),
                BinK::Le => return Value::from_bool(x <= y),
                BinK::Gt => return Value::from_bool(x > y),
                BinK::Ge => return Value::from_bool(x >= y),
                BinK::Eq => return Value::from_bool(x == y),
                BinK::Ne => return Value::from_bool(x != y),
                _ => {}
            }
        }
    } else if flo2(a, b) {
        let fl = redef();
        let (x, y) = (a.as_flonum(), b.as_flonum());
        if fl & REDEF_FLOAT_ARITH == 0 {
            match k {
                BinK::Add => return float_val(th, x + y),
                BinK::Sub => return float_val(th, x - y),
                BinK::Mul => return float_val(th, x * y),
                BinK::Div => return float_val(th, x / y),
                _ => {}
            }
        }
        if fl & REDEF_FLOAT_CMP == 0 {
            match k {
                BinK::Lt => return Value::from_bool(x < y),
                BinK::Le => return Value::from_bool(x <= y),
                BinK::Gt => return Value::from_bool(x > y),
                BinK::Ge => return Value::from_bool(x >= y),
                BinK::Eq => return Value::from_bool(x == y),
                BinK::Ne => return Value::from_bool(x != y),
                _ => {}
            }
        }
    }
    match k {
        BinK::Add => rt::jd_rt_op_add(th, a, b),
        BinK::Sub => rt::jd_rt_op_sub(th, a, b),
        BinK::Mul => rt::jd_rt_op_mul(th, a, b),
        BinK::Div => rt::jd_rt_op_div(th, a, b),
        BinK::Mod => rt::jd_rt_op_mod(th, a, b),
        BinK::Lt => rt::jd_rt_op_lt(th, a, b),
        BinK::Le => rt::jd_rt_op_le(th, a, b),
        BinK::Gt => rt::jd_rt_op_gt(th, a, b),
        BinK::Ge => rt::jd_rt_op_ge(th, a, b),
        BinK::Eq => rt::jd_rt_op_eq(th, a, b),
        BinK::Ne => rt::jd_rt_op_neq(th, a, b),
        BinK::Aref => rt::jd_rt_op_aref(th, a, b),
        BinK::Lshift => rt::jd_rt_op_lshift(th, a, b),
    }
}

/// Interpreter state of one activation (what compiled code keeps in SSA
/// values): the frame and the environments.
struct Cx {
    th: *mut ThreadHead,
    /// Current frame: the activation's own, or (resumed inlined code,
    /// ADR-0003) the virtual frame of an inlined callee.
    fr: *mut Frame,
    own: *mut Frame,
    /// Virtual frames of the deoptimised compiled code (`FramePush` slots).
    ifrs: *mut Frame,
    self_: Value,
    myenv: Value,
    outer: Value,
    regs: *mut Value,
    m: &'static Module,
    fi: usize,
    nregs: usize,
    /// Base of the bind-args / scratch area.
    scratch: usize,
    /// First TracePoint#binding for this activation, if requested. Each
    /// callback receives a wrapper sharing its lexical environments.
    trace_binding: Value,
    /// End of argument/default initialisation for a pending call hook.
    trace_call_pc: u32,
    /// The activation was taken over by compiled code (OSR): `run`'s result
    /// is final (the frame is already unlinked).
    osr_done: bool,
}

impl Cx {
    #[inline(always)]
    unsafe fn g(&self, r: R) -> Value {
        *self.regs.add(r as usize)
    }
    #[inline(always)]
    unsafe fn s(&self, r: R, v: Value) {
        *self.regs.add(r as usize) = v
    }
    fn sym(&self, s: jdruby_ir::SymId) -> Value {
        self.m.syms[s.0 as usize]
    }
    fn child_env(&self) -> Value {
        if !self.m.prog.funcs[self.fi].env_slots.is_empty() {
            self.myenv
        } else {
            self.outer
        }
    }
    #[inline]
    unsafe fn env_at(&self, hops: u32) -> Value {
        // yj7: every env pointer may be a materialised frame Env (env_live)
        if hops == NOH {
            return rt::env_live(self.myenv);
        }
        let mut e = rt::env_live(self.outer);
        for _ in 0..hops {
            e = rt::env_live(*((e.0 as *const u8).add(ENV_PARENT_OFFSET) as *const Value));
        }
        e
    }
    unsafe fn make_proc(&self, f: *const IFunc, lambda: bool) -> Value {
        rt::jd_rt_make_proc(self.th, self.fr, code_of(&*f), f as *const FuncMeta, self.child_env(), lambda as u64)
    }
    /// Calls `k` with a pointer to the values of `rs` laid out contiguously
    /// (a native-stack buffer: the values are also in registers).
    #[inline]
    unsafe fn with_argv<T>(&self, rs: &[R], k: impl FnOnce(*const Value) -> T) -> T {
        if rs.is_empty() {
            return k(std::ptr::null());
        }
        if rs.len() <= 8 {
            let mut b = [NIL; 8];
            for (i, &r) in rs.iter().enumerate() {
                b[i] = self.g(r);
            }
            let r = k(b.as_ptr());
            std::hint::black_box(&b);
            r
        } else {
            let v: Vec<Value> = rs.iter().map(|&r| self.g(r)).collect();
            k(v.as_ptr())
        }
    }
    fn exec_fn(&self, body: jdruby_ir::FuncId) -> &'static IFunc {
        self.m.lits().func(body.0 as usize)
    }
    unsafe fn exec_body(&self, module: Value, body: jdruby_ir::FuncId) -> Value {
        let f = self.exec_fn(body);
        NEXT.with(|n| n.set(f));
        let r = rt::jd_rt_exec_body(self.th, self.fr, module, tramp as JdFn, &f.meta);
        NEXT.with(|n| n.set(std::ptr::null()));
        r
    }
}

#[inline]
unsafe fn send(cx: &Cx, s: &SendOp) -> Value {
    let recv = cx.g(s.recv);
    // yj4: a block literal lives in this native frame (stack proc) when
    // JDRUBY_STACK_PROC=1; the callee boundary escapes it if needed
    let mut slot = std::mem::MaybeUninit::<rt::RProc>::uninit();
    let mut stack = false;
    let mut blk = match s.blk {
        Blk::None => NIL,
        Blk::Pass(r) => cx.g(r),
        Blk::Lit(f) => {
            if rt::stack_proc_on() {
                stack = true;
                rt::stack_proc_make(slot.as_mut_ptr(), cx.fr, code_of(&*f), f as *const FuncMeta, cx.child_env())
            } else {
                cx.make_proc(f, false)
            }
        }
    };
    if stack {
        let r = send_with(cx, s, recv, &mut blk);
        rt::stack_proc_exit(blk);
        std::hint::black_box(&slot);
        return r;
    }
    send_with(cx, s, recv, &mut blk)
}

#[inline(always)]
unsafe fn send_with(cx: &Cx, s: &SendOp, recv: Value, blk: &mut Value) -> Value {
    let th = cx.th;
    let blk = *blk;
    let cc = s.cc.get();
    cx.with_argv(&s.args, |av| {
        if s.flags & (CALL_SPLAT | CALL_KWARGS | CALL_BLOCK_PASS) == 0 && recv.is_heap() {
            let w = &(*cc).words;
            let cls = *((recv.0 as *const u64).add(1));
            if w[0] == cls && w[0] != 0 && w[1] == method_serial() {
                let probe = 0u8;
                let sp = &probe as *const u8 as usize;
                let lim = *((th as *const u8).add(THREAD_STACK_LIMIT_OFFSET) as *const usize);
                if sp >= lim {
                    *((th as *mut u8).add(THREAD_KW_OFFSET)) = 0;
                    let func: JdFn = std::mem::transmute(w[3] as usize);
                    let blk = if rt::is_stack_proc(blk) && !rt::blk_ok(Value(w[2])) { rt::block_escape(blk) } else { blk };
                    let recv = rt::recv_escape(recv, Value(w[2]));
                    return func(th, recv, s.args.len(), av, blk, Value(w[2]));
                }
            }
        }
        rt::jd_rt_send(th, recv, s.name, s.args.len(), av, blk, s.flags, cc)
    })
}

#[cold]
unsafe fn trace_frame_event(cx: &mut Cx, event: u32, value: Value) -> Value {
    if !rt::trace_on(event) && cx.trace_binding.is_nil() {
        return NIL;
    }
    let table = &cx.m.prog.register_locals;
    if cx.fr == cx.own {
        if let Ok(pos) = table.binary_search_by_key(&(cx.fi as u32), |(fi, _)| *fi) {
            return rt::trace_interpreted(cx.th, event, cx.fr, value, cx.regs, cx.nregs, &table[pos].1, &mut cx.trace_binding);
        }
    }
    rt::jd_rt_trace(cx.th, event, cx.fr, value)
}

/// The lowerer emits a Poll after method parameters or a jump to the
/// redo target after block parameters. Each default rejoins at the else
/// target of its BranchUndef. Start there to skip any control flow of the
/// default itself. Only called when an entry event is being observed.
#[cold]
fn trace_call_pc(code: &Code, event: u32) -> u32 {
    use rt::trace_ev::{B_CALL, CALL};
    if !matches!(event, CALL | B_CALL) {
        return NOH;
    }
    let cached = code.trace_call_pc.load(Relaxed);
    if cached != NOH {
        return cached;
    }
    let start = code.ops.iter().rev().find_map(|op| match op {
        Op::BrUndef(_, _, target) => Some(*target as usize),
        _ => None,
    }).unwrap_or(0);
    let pc = code.ops.iter().enumerate().skip(start)
        .find(|(_, op)| matches!((event, op), (CALL, Op::Poll) | (B_CALL, Op::Jump(_))))
        .map_or(NOH, |(pc, _)| pc as u32);
    code.trace_call_pc.store(pc, Relaxed);
    pc
}

unsafe fn exec(
    f: &'static IFunc,
    code: &Code,
    regs: *mut Value,
    th: *mut ThreadHead,
    self_: Value,
    argc: usize,
    argv: *const Value,
    blk: Value,
    data: Value,
) -> Value {
    let m = f.module();
    let fi = f.fi as usize;
    let pf = &m.prog.funcs[fi];
    let mut frame = Frame {
        prev: (*th).frame,
        self_,
        data,
        blk,
        env: NIL,
        meta: &f.meta,
        line: pf.line,
        flags: 0,
        specials: NIL,
    };
    let fr: *mut Frame = &mut frame;
    (*th).frame = fr;
    let outer = if matches!(pf.kind, FuncKind::Block | FuncKind::Lambda | FuncKind::Eval) {
        *((data.0 as *const u8).add(PROC_ENV_OFF) as *const Value)
    } else {
        NIL
    };
    let mut cx = Cx {
        th,
        fr,
        own: fr,
        ifrs: std::ptr::null_mut(),
        self_,
        myenv: outer,
        outer,
        regs,
        m,
        fi,
        nregs: code.nregs,
        scratch: code.nregs,
        trace_binding: NIL,
        trace_call_pc: NOH,
        osr_done: false,
    };
    let pr = &pf.params;
    let bound = if pr.is_simple() {
        let strict = matches!(pf.kind, FuncKind::Method | FuncKind::Lambda);
        if strict && argc != pr.req as usize {
            rt::jd_rt_arity_error(th, fr, argc as _, pr.req as _);
            false
        } else {
            for i in 0..(pr.req as usize).min(argc) {
                *regs.add(i) = *argv.add(i);
            }
            true
        }
    } else {
        let n = pr.slot_count() as usize;
        let locals = regs.add(cx.nregs);
        let ba = rt::jd_rt_bind_args(th, fr, &f.meta, argc as _, argv, locals);
        if ba.is_undef() {
            false
        } else {
            let kwbase = (pr.req + pr.opt + pr.rest as u32 + pr.post) as usize;
            let perm = kw_perm(pr);
            for i in 0..n {
                let r = if i >= kwbase && i < kwbase + perm.len() { kwbase + perm[i - kwbase] } else { i };
                *regs.add(r) = *locals.add(i);
            }
            for i in 0..n {
                *locals.add(i) = NIL;
            }
            true
        }
    };
    cx.scratch = cx.nregs + pr.slot_count() as usize;
    // yj7: frame Env after the slots (run_code sized the array for it)
    let senv = bound && code.senv != 0 && rt::stack_env_on();
    if bound && !pf.env_slots.is_empty() {
        cx.myenv = if senv {
            rt::stack_env_make(regs.add(code.nslots), outer, pf.env_slots.len())
        } else {
            rt::stack_env_heap_note(code.senv_why as usize);
            rt::jd_rt_env_new(th, outer, pf.env_slots.len() as _)
        };
        (*fr).env = cx.myenv;
        if pf.kind == FuncKind::Eval {
            m.eval_env.set(cx.myenv);
        }
    }
    // TracePoint :call/:b_call/:class and their exits can be enabled
    // independently, including by this activation or a thread it resumes.
    let entry_ev = if bound && rt::TRACE_MASK.load(Relaxed) != 0 { trace_events(pf.kind).0 } else { 0 };
    if entry_ev != 0 && rt::trace_on(entry_ev) {
        cx.trace_call_pc = trace_call_pc(code, entry_ev);
    }
    let r = if entry_ev != 0 && cx.trace_call_pc == NOH && trace_frame_event(&mut cx, entry_ev, NIL).is_undef() {
        UNDEF_EXIT
    } else if bound {
        match f.bl.load(Relaxed) {
            0 | 1 => run(f, code, &mut cx, 0),
            _ if cx.trace_call_pc != NOH => run(f, code, &mut cx, 0),
            b => std::mem::transmute::<usize, baseline::BlFn>(b)(&mut cx, 0),
        }
    } else {
        UNDEF_EXIT
    };
    let exit_ev = if bound && rt::TRACE_MASK.load(Relaxed) != 0 { trace_events(pf.kind).1 } else { 0 };
    let r = if (exit_ev != 0 || !cx.trace_binding.is_nil()) && !cx.osr_done && cx.trace_call_pc == NOH {
        let rv = if r.0 == UNDEF_EXIT.0 || r.is_undef() { NIL } else { r };
        (*th).frame = fr;
        if trace_frame_event(&mut cx, exit_ev, rv).is_undef() { UNDEF_EXIT } else { r }
    } else {
        r
    };
    if senv {
        rt::stack_env_exit(Value::from_ptr(regs.add(code.nslots) as *mut Header));
    }
    if cx.osr_done {
        std::hint::black_box(&frame);
        return r;
    }
    let r = if r.0 == UNDEF_EXIT.0 {
        if pf.catches_return {
            rt::jd_rt_catch(th, fr, THROW_RETURN)
        } else {
            Value::UNDEF
        }
    } else {
        r
    };
    (*th).frame = frame.prev;
    std::hint::black_box(&frame);
    r
}

/// (entry, exit) trace events of a function kind.
#[cold]
fn trace_events(k: FuncKind) -> (u32, u32) {
    use rt::trace_ev::*;
    match k {
        FuncKind::Method => (CALL, RETURN),
        FuncKind::Block | FuncKind::Lambda => (B_CALL, B_RETURN),
        FuncKind::ClassBody => (CLASS, END),
        _ => (0, 0),
    }
}

/// Internal marker: leave through `exit_undef` (never a Ruby value: it is a
/// misaligned non-immediate pattern).
const UNDEF_EXIT: Value = Value(0x7fff_ffff_ffff_fff8);

unsafe fn run(f: &'static IFunc, code: &Code, cx: &mut Cx, pc0: usize) -> Value {
    let ops = &code.ops[..];
    let th = cx.th;
    let mut pc: usize = pc0;
    macro_rules! exc {
        () => {{
            let h = code.hand_at(pc - 1);
            if h == NOH {
                return UNDEF_EXIT;
            }
            pc = h as usize;
            continue;
        }};
    }
    macro_rules! chk {
        ($v:expr) => {{
            let v = $v;
            if v.is_undef() {
                exc!();
            }
            v
        }};
    }
    loop {
        let op = ops.get_unchecked(pc);
        pc += 1;
        match op {
            Op::Imm(d, v) => cx.s(*d, *v),
            Op::SelfV(d) => cx.s(*d, cx.self_),
            Op::Mov(d, s) => cx.s(*d, cx.g(*s)),
            Op::Str(d, l) => {
                let v = rt::jd_rt_str_new(th, l.p, l.n as _, l.fl);
                cx.s(*d, v)
            }
            Op::FStr(d, l) => cx.s(*d, fstr_op(th, l.n, l.fl, l.p, &l.c)),
            Op::ReLit(d, r) => {
                let v = chk!(relit_op(th, cx.g(r.src), r.o, &r.c));
                cx.s(*d, v)
            }
            Op::EnvGet(d, hops, slot) => {
                let e = cx.env_at(*hops);
                cx.s(*d, *((e.0 as *const u8).add(ENV_SLOTS_OFFSET + 8 * *slot as usize) as *const Value))
            }
            Op::EnvSet(hops, slot, s) => {
                let e = cx.env_at(*hops);
                let v = cx.g(*s);
                *((e.0 as *mut u8).add(ENV_SLOTS_OFFSET + 8 * *slot as usize) as *mut Value) = v;
                if v.is_heap() {
                    rt::jd_rt_write_barrier(e.0 as *mut Header, v);
                }
            }
            Op::IvarGet(d, ns) => {
                let (name, sc) = (&ns.name, &ns.sc);
                let s = cx.self_;
                let w = &(*sc.get()).words;
                if s.is_heap() {
                    let h = s.0 as *const u64;
                    let (fl, cls) = (*h, *h.add(1));
                    let idx = w[1].wrapping_sub(1);
                    if cls == w[0] && idx < fl >> 32 {
                        let raw = *((s.0 as *const u8).add(OBJ_SLOTS_OFFSET + 8 * idx as usize) as *const Value);
                        cx.s(*d, if raw.is_undef() { NIL } else { raw });
                        continue;
                    }
                }
                let v = chk!(rt::jd_rt_ivar_get(th, s, *name, sc.get()));
                cx.s(*d, v)
            }
            Op::IvarSet(src, ns) => {
                let (name, sc) = (&ns.name, &ns.sc);
                let s = cx.self_;
                let v = cx.g(*src);
                let w = &(*sc.get()).words;
                if s.is_heap() {
                    let h = s.0 as *const u64;
                    let (fl, cls) = (*h, *h.add(1));
                    let idx = w[1].wrapping_sub(1);
                    if cls == w[0] && idx < fl >> 32 && fl & FL_FROZEN == 0 {
                        *((s.0 as *mut u8).add(OBJ_SLOTS_OFFSET + 8 * idx as usize) as *mut Value) = v;
                        if v.is_heap() {
                            rt::jd_rt_write_barrier(s.0 as *mut Header, v);
                        }
                        continue;
                    }
                }
                chk!(rt::jd_rt_ivar_set(th, s, *name, v, sc.get()));
            }
            Op::ConstTop(d, ns) => {
                let (name, sc) = (&ns.name, &ns.sc);
                let w = &(*sc.get()).words;
                if w[0] == const_serial() {
                    cx.s(*d, Value(w[1]));
                } else {
                    let v = chk!(ic_const::top_miss(th, *name, sc.get()));
                    cx.s(*d, v)
                }
            }
            Op::ConstScoped(d, ss) => {
                let v = chk!(ic_const::scoped_get(th, cx.g(ss.b), ss.name, ss.c.get()));
                cx.s(*d, v)
            }
            Op::ConstLex(d, ns) => {
                let (name, sc) = (&ns.name, &ns.sc);
                let w = &(*sc.get()).words;
                if w[0] == const_serial() && w[1] != 0 {
                    cx.s(*d, Value(w[1]));
                } else {
                    let v = chk!(rt::jd_rt_const_get(th, cx.fr, *name, sc.get()));
                    cx.s(*d, v)
                }
            }
            Op::Send(s) => {
                let v = chk!(send(cx, s));
                cx.s(s.dst, v)
            }
            Op::Bin(k, d, a, b) => {
                let v = chk!(binop(th, *k, cx.g(*a), cx.g(*b)));
                cx.s(*d, v)
            }
            Op::Aset(d, r3) => {
                let [a, i, v] = &**r3;
                let r = chk!(rt::jd_rt_op_aset(th, cx.g(*a), cx.g(*i), cx.g(*v)));
                cx.s(*d, r)
            }
            Op::Yield(d, y) => {
                let (args, fl) = (&*y.args, &y.fl);
                let v = chk!(cx.with_argv(args, |av| rt::jd_rt_yield(th, cx.fr, args.len() as _, av, *fl)));
                cx.s(*d, v)
            }
            Op::Arr(d, elems) => {
                let elems = &**elems;
                let v = cx.with_argv(elems, |av| rt::jd_rt_array_new(th, elems.len() as _, av));
                cx.s(*d, v)
            }
            Op::Not(d, s) => {
                let v = cx.g(*s);
                if redef() & REDEF_NOT == 0 {
                    cx.s(*d, Value::from_bool(v.0 & !NIL_BITS == 0))
                } else {
                    let r = chk!(rt::jd_rt_op_not(th, v));
                    cx.s(*d, r)
                }
            }
            Op::IsNil(d, s) => cx.s(*d, Value::from_bool(cx.g(*s).0 == NIL_BITS)),
            Op::IsType(d, s, t) => cx.s(*d, Value::from_bool(is_type(cx.g(*s), *t))),
            Op::Position(n) => (*cx.fr).line = *n,
            Op::Line(n) => {
                (*cx.fr).line = *n;
                if rt::trace_on(rt::trace_ev::LINE) {
                    chk!(trace_frame_event(cx, rt::trace_ev::LINE, NIL));
                }
            }
            Op::Coverage(counter) => coverage::hit(cx, *counter),
            Op::Poll => {
                if (pc - 1) as u32 == cx.trace_call_pc {
                    cx.trace_call_pc = NOH;
                    chk!(trace_frame_event(cx, rt::trace_ev::CALL, NIL));
                }
                if std::ptr::read_volatile(&(*th).interrupt) != 0 {
                    chk!(rt::jd_rt_poll(th));
                }
            }
            Op::FrameSet(s) => {
                if *s == NOH || !cx.ifrs.is_null() {
                    cx.fr = if *s == NOH { cx.own } else { cx.ifrs.add(*s as usize) };
                    (*th).frame = cx.fr;
                }
            }
            Op::FramePush(s, fs) => {
                let (func, recv, data) = (&fs.func, &fs.recv, &fs.data);
                if !cx.ifrs.is_null() {
                    let nf = cx.ifrs.add(*s as usize);
                    let pf = &*(*func);
                    nf.write(Frame {
                        prev: cx.fr,
                        self_: cx.g(*recv),
                        data: cx.g(*data),
                        blk: NIL,
                        env: NIL,
                        meta: &pf.meta,
                        line: pf.meta.line,
                        flags: 0,
                        specials: NIL,
                    });
                    cx.fr = nf;
                    (*th).frame = nf;
                }
            }
            Op::Gen(i) => {
                if gen(cx, i).is_undef() {
                    exc!();
                }
            }
            Op::Jump(t) => {
                if (pc - 1) as u32 == cx.trace_call_pc {
                    cx.trace_call_pc = NOH;
                    chk!(trace_frame_event(cx, rt::trace_ev::B_CALL, NIL));
                }
                let t = *t as usize;
                if t < pc {
                    if back_edge(f) {
                        if let Some(v) = osr(f, code, cx, t) {
                            return v;
                        }
                    }
                    // baseline tier: continue this activation in its code
                    if (f.loops.load(Relaxed) == baseline::loop_threshold() || baseline::reenter(cx)) && !cx.osr_done {
                        if let Some(b) = baseline::enter_loop(f) {
                            return b(cx, t as u64);
                        }
                    }
                }
                pc = t;
            }
            Op::Br(c, t, e) => {
                let t = if cx.g(*c).truthy() { *t } else { *e } as usize;
                if t < pc {
                    if back_edge(f) {
                        if let Some(v) = osr(f, code, cx, t) {
                            return v;
                        }
                    }
                    if (f.loops.load(Relaxed) == baseline::loop_threshold() || baseline::reenter(cx)) && !cx.osr_done {
                        if let Some(b) = baseline::enter_loop(f) {
                            return b(cx, t as u64);
                        }
                    }
                }
                pc = t;
            }
            Op::BrUndef(r, t, e) => {
                pc = if cx.g(*r).is_undef() { *t } else { *e } as usize;
            }
            Op::Ret(r) => return cx.g(*r),
            Op::Raise(r) => {
                rt::jd_rt_raise(th, cx.g(*r));
                exc!();
            }
            Op::Throw(k, r) => {
                rt::jd_rt_throw(th, cx.fr, *k, cx.g(*r));
                exc!();
            }
            Op::Prop => exc!(),
        }
    }
}

/// Counts a loop back edge; true when this activation should try to move to
/// compiled code (on-stack replacement) now.
#[inline]
fn back_edge(f: &'static IFunc) -> bool {
    let n = f.loops.load(Relaxed).wrapping_add(1);
    f.loops.store(n, Relaxed);
    let t = loop_threshold();
    n >= t && (n - t) % 64 == 0 && cur_tier() == 1
}

/// On-stack replacement at the loop header `pc`: compiles (once per header)
/// a variant of the function entering that block with this activation's
/// registers and frame, runs it, and returns its (final) result.
#[inline(never)]
unsafe fn osr(f: &'static IFunc, code: &Code, cx: &mut Cx, pc: usize) -> Option<Value> {
    poll_jit();
    // tracing (TracePoint): stay in the interpreter, which fires the events
    if f.module().is_deopt() || tracing_code() || coverage::measuring(f.module()) {
        return None;
    }
    let bb = code.starts.binary_search(&(pc as u32)).ok()?;
    let tab = f.osr_tab();
    let addr = match tab.iter().find(|x| x.0 == bb as u32) {
        Some(x) => x.1,
        None => {
            HOOKS.get()?;
            tab.push((bb as u32, OSR_PENDING));
            submit(Job { f, osr: Some(bb as u32), nospec: false, ban: vec![], t0: std::time::Instant::now() });
            let tab = &*f.osr_tab();
            tab.iter().find(|x| x.0 == bb as u32).map(|x| x.1).unwrap_or(0)
        }
    };
    if addr == 0 || addr == OSR_PENDING {
        return None;
    }
    type OsrFn = unsafe extern "C" fn(*mut ThreadHead, Value, *mut Value, Value, Value, *mut Frame) -> Value;
    let of: OsrFn = std::mem::transmute(addr);
    let fr = cx.fr;
    // yj7: compiled code keeps no frame Env (it reads (*fr).env without a forward check)
    if (*fr).env == cx.myenv && rt::is_stack_env(cx.myenv) {
        let e = rt::env_escape(cx.myenv);
        cx.myenv = e;
        (*fr).env = e;
    }
    let r = of(cx.th, cx.self_, cx.regs, (*fr).blk, (*fr).data, fr);
    cx.osr_done = true;
    Some(r)
}

// ---------------------------------------------------------------------------
// deoptimisation (ADR-0003)
//
// The mirror image of `osr`: compiled code (built from the optimised
// program, or from an OSR program, both kept here as "deopt modules")
// leaves at a deopt point (b, i) of HIR function `fi` by spilling its live
// registers (raw doubles boxed) into an array and calling `jd_deopt` with
// its own, linked frame. The interpreter decodes the same HIR function
// (one op per instruction: pc = starts[b] + i), continues there with those
// registers, that frame and its env/handlers, and returns the function's
// result, unlinking the frame like a normal return; compiled code returns
// that value to its caller. The deopt point's metadata is therefore the
// spill sequence plus the position word:
//   bits 63..48  OSR root + 1 (0 = the whole-program optimised compile)
//   bits 47..44  reason (DEOPT_GUARD / DEOPT_ASSUME / DEOPT_FORCED)
//   bits 43..22  block, bits 21..0 instruction index.

pub const DEOPT_GUARD: u64 = 1;
pub const DEOPT_ASSUME: u64 = 2;
pub const DEOPT_FORCED: u64 = 3;
/// Inlining-guard miss of a scalar-replaced function (its generic copy runs
/// here); counts toward `DEOPT_LIMIT` only.
pub const DEOPT_EXIT: u64 = 4;
/// Deopts of one function after which its compiled code is retired (new
/// calls interpret it; it is not compiled again).
const DEOPT_LIMIT: u32 = 16;
/// Failed-guard deopts after which the function is recompiled without the
/// failing speculations (at most 3 times).
const GUARD_LIMIT: u32 = 4;

fn deopt_module(m: &'static Module, root: usize) -> &'static Module {
    let mk = |p: Program| -> &'static Module {
        let d = load(p);
        d.lits.set(m);
        for f in d.funcs_iter() {
            f.rel.store(REL_NEVER, Relaxed); // resumed activations use their ops
        }
        d
    };
    if root == 0 {
        return m.jit().dopt.get_or_init(|| mk(Program::clone(m.jit().opt.get().expect("deopt without an optimised program"))));
    }
    let tab = unsafe { (&mut *m.jit().dosr.get()).get_or_insert_with(Default::default) };
    if let Some(x) = tab.iter().find(|x| x.0 as usize == root - 1) {
        return x.1;
    }
    let h = HOOKS.get().expect("deopt without hooks");
    let d = mk((h.optimize_osr)(&m.prog, root - 1));
    tab.push(((root - 1) as u32, d));
    d
}

/// `JDRUBY_DEOPT_EVERY=N`: every Nth forced-deopt test point deopts (code
/// compiled with the variable set carries such a point before every
/// instruction it could resume at).
#[no_mangle]
pub extern "C" fn jd_deopt_tick() -> u64 {
    static N: OnceLock<u64> = OnceLock::new();
    static C: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = *N.get_or_init(|| std::env::var("JDRUBY_DEOPT_EVERY").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
    if n == 0 {
        return 0;
    }
    (C.fetch_add(1, Relaxed) % n == n - 1) as u64
}

/// Called by compiled code when the typed guard at `pos` (same encoding as a
/// deopt position) took its local side exit for the Nth time: the
/// speculation there is banned and the function recompiled without it (at
/// most 3 recompiles per function). The caller continues in its generic copy.
#[no_mangle]
pub unsafe extern "C" fn jd_guard_fail(meta: *const FuncMeta, pos: u64) {
    let f = &*(meta as *const IFunc);
    assert_eq!(f.magic, MAGIC, "jd_guard_fail: not an interpreter meta");
    let m = f.module();
    let root = (pos >> 48) as usize;
    let b = ((pos >> 22) & 0x3f_ffff) as u32;
    let i = (pos & 0x3f_ffff) as u32;
    if root != 0 || m.is_deopt() {
        return;
    }
    let bans = (&mut *m.jit().bans.get()).get_or_insert_with(Default::default);
    if !bans.contains(&(f.fi, b, i)) {
        bans.push((f.fi, b, i));
    }
    if f.respec_ok() {
        if tier_log() {
            eprintln!("jdruby tier: recompiling {} without the failing speculations {bans:?}", m.prog.funcs[f.fi as usize].name);
        }
        submit(Job { f, osr: None, nospec: true, ban: (**bans).clone(), t0: std::time::Instant::now() });
    }
}

/// Deopt entry called by compiled code (see above). `regs` holds the
/// function's `nregs` registers; `fr` is its linked frame.
#[no_mangle]
pub unsafe extern "C" fn jd_deopt(
    th: *mut ThreadHead,
    fr: *mut Frame,
    meta: *const FuncMeta,
    pos: u64,
    regs: *const Value,
    ifrs: *mut Frame,
    cur: i64,
    raw: *const u32,
) -> Value {
    let f = &*(meta as *const IFunc);
    assert_eq!(f.magic, MAGIC, "jd_deopt: not an interpreter meta");
    let m = f.module();
    let root = (pos >> 48) as usize;
    let why = (pos >> 44) & 15;
    let b = ((pos >> 22) & 0x3f_ffff) as usize;
    let i = (pos & 0x3f_ffff) as usize;
    let dm = deopt_module(m, root);
    let df = dm.func(f.fi as usize);
    let code = df.code();
    let pc = code.starts[b] as usize + i;
    if why != DEOPT_FORCED {
        let n = f.deopts.fetch_add(1, Relaxed) + 1;
        if tier_log() {
            let r = match why {
                DEOPT_GUARD => "failed guard",
                DEOPT_EXIT => "inlining guard miss in scalar-replaced code",
                _ => "invalidated assumption",
            };
            eprintln!("jdruby tier: deopt {} ({}:{}) at bb{b}:{i}: {r} (#{n})", m.prog.funcs[f.fi as usize].name, m.prog.file, (*fr).line);
        }
        let bans = (&mut *m.jit().bans.get()).get_or_insert_with(Default::default);
        if why == DEOPT_GUARD && root == 0 && !bans.contains(&(f.fi, b as u32, i as u32)) {
            bans.push((f.fi, b as u32, i as u32));
        }
        let noassume = (f.fi, u32::MAX, u32::MAX);
        let is_method = m.prog.funcs[f.fi as usize].kind == FuncKind::Method;
        // the code the method entry runs now: installed by promotion
        // (`compiled`) or with its parent's unit (a def inside a compiled
        // body: only the entry knows it)
        let entry_code = |f: &IFunc| -> usize {
            if is_method {
                let me = rt::rme((*fr).data);
                if me.meta() == &f.meta as *const FuncMeta && me.func as usize != tramp as usize {
                    return me.func as usize;
                }
            }
            f.compiled.load(Relaxed)
        };
        if why == DEOPT_ASSUME && !bans.contains(&noassume) && f.respec_ok() {
            // an assumption of the unit broke (its invalid word / an
            // operator bit is set): recompile it as guarded code
            bans.push(noassume);
            f.compiled.store(entry_code(f), Relaxed);
            if tier_log() {
                eprintln!("jdruby tier: recompiling {} as guarded code (assumption broken)", m.prog.funcs[f.fi as usize].name);
            }
            submit(Job { f, osr: None, nospec: true, ban: (**bans).clone(), t0: std::time::Instant::now() });
        } else if n == GUARD_LIMIT && why == DEOPT_GUARD && f.respec_ok() {
            // typed speculations keep failing: recompile without them
            if tier_log() {
                eprintln!("jdruby tier: recompiling {} without the failing speculations {bans:?}", m.prog.funcs[f.fi as usize].name);
            }
            submit(Job { f, osr: None, nospec: true, ban: (**bans).clone(), t0: std::time::Instant::now() });
        } else if n == DEOPT_LIMIT {
            let c = entry_code(f);
            f.compiled.store(0, Relaxed);
            if c != 0 && is_method && !TRAMPED.load(Relaxed) {
                rt::me_replace_code(&f.meta, std::mem::transmute::<usize, JdFn>(c), tramp as JdFn);
            }
            if tier_log() {
                eprintln!("jdruby tier: retired compiled {} after {n} deopts", m.prog.funcs[f.fi as usize].name);
            }
        }
    }
    let n = code.nslots;
    if n <= 16 {
        resume_n::<16>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    } else if n <= 64 {
        resume_n::<64>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    } else if n <= 256 {
        resume_n::<256>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    } else if n <= 1024 {
        resume_n::<1024>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    } else if n <= 4096 {
        resume_n::<4096>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    } else if n <= 16384 {
        resume_n::<16384>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    } else if n <= 65536 {
        resume_n::<65536>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    } else {
        assert!(n <= 262144, "jd_deopt: function too large");
        resume_n::<262144>(df, code, th, fr, regs, pc, ifrs, cur, raw)
    }
}

#[inline(never)]
unsafe fn resume_n<const N: usize>(
    f: &'static IFunc,
    code: &Code,
    th: *mut ThreadHead,
    fr: *mut Frame,
    rin: *const Value,
    pc: usize,
    ifrs: *mut Frame,
    cur: i64,
    raw: *const u32,
) -> Value {
    // the register array lives on the native stack: the conservative scan
    // sees it (as it sees the compiled code's spill array until we return)
    let mut a: [std::mem::MaybeUninit<Value>; N] = [const { std::mem::MaybeUninit::uninit() }; N];
    for (k, x) in a.iter_mut().take(code.nslots).enumerate() {
        x.write(if k < code.nregs { *rin.add(k) } else { NIL });
    }
    let regs = a.as_mut_ptr() as *mut Value;
    // registers that held raw doubles (bits): box them (allocation may run
    // the GC: the bits are harmless to the conservative scan)
    if !raw.is_null() {
        let mut k = 0;
        while *raw.add(k) != u32::MAX {
            let r = *raw.add(k) as usize;
            *regs.add(r) = float_val(th, f64::from_bits((*regs.add(r)).0));
            k += 1;
        }
    }
    let m = f.module();
    let fi = f.fi as usize;
    let pf = &m.prog.funcs[fi];
    let data = (*fr).data;
    let outer = if matches!(pf.kind, FuncKind::Block | FuncKind::Lambda | FuncKind::Eval) {
        *((data.0 as *const u8).add(PROC_ENV_OFF) as *const Value)
    } else {
        NIL
    };
    let myenv = if pf.env_slots.is_empty() { outer } else { (*fr).env };
    let mut cx = Cx {
        th,
        fr: if cur >= 0 { ifrs.add(cur as usize) } else { fr },
        own: fr,
        ifrs,
        self_: (*fr).self_,
        myenv,
        outer,
        regs,
        m,
        fi,
        nregs: code.nregs,
        scratch: code.nregs + pf.params.slot_count() as usize,
        trace_binding: NIL,
        trace_call_pc: NOH,
        osr_done: false,
    };
    let r = run(f, code, &mut cx, pc);
    let r = if r.0 == UNDEF_EXIT.0 {
        if pf.catches_return {
            rt::jd_rt_catch(th, fr, THROW_RETURN)
        } else {
            Value::UNDEF
        }
    } else {
        r
    };
    (*th).frame = (*fr).prev;
    std::hint::black_box(&a);
    r
}

fn special(s: Special) -> (u64, u64) {
    match s {
        Special::LastMatch => (0, 0),
        Special::NthMatch(n) => (1, n as u64),
        Special::MatchAll => (2, 0),
        Special::PreMatch => (3, 0),
        Special::PostMatch => (4, 0),
        Special::LastParen => (5, 0),
        Special::LastLine => (6, 0),
    }
}

unsafe fn const_base(cx: &Cx, b: ConstBase) -> Value {
    match b {
        ConstBase::Lexical | ConstBase::Top => Value::UNDEF,
        ConstBase::Scoped(r) => cx.g(r),
    }
}

/// Rare instructions. Returns UNDEF when an exception is pending.
#[inline(never)]
unsafe fn gen(cx: &Cx, i: &Inst) -> Value {
    let th = cx.th;
    let fr = cx.fr;
    let p = &cx.m.prog;
    macro_rules! set {
        ($d:expr, $v:expr) => {{
            let v = $v;
            if v.is_undef() {
                return v;
            }
            cx.s($d, v);
            v
        }};
    }
    match i {
        Inst::Int(d, n) => {
            let s = n.to_string();
            set!(*d, rt::jd_rt_int_from_str(th, s.as_ptr(), s.len() as _, 10))
        }
        Inst::BigInt(d, s) => {
            let b = &p.strings[s.0 as usize];
            set!(*d, rt::jd_rt_int_from_str(th, b.as_ptr(), b.len() as _, 10))
        }
        Inst::Float(d, x) => set!(*d, float_val(th, *x)),
        Inst::GvarGet { dst, name } => set!(*dst, rt::jd_rt_gvar_get(th, cx.sym(*name))),
        Inst::GvarSet { name, src } => rt::jd_rt_gvar_set(th, cx.sym(*name), cx.g(*src)),
        Inst::CvarGet { dst, name } => set!(*dst, rt::jd_rt_cvar_get(th, fr, cx.sym(*name))),
        Inst::CvarSet { name, src } => rt::jd_rt_cvar_set(th, fr, cx.sym(*name), cx.g(*src)),
        Inst::ConstGet { dst, base, name } => {
            let n = cx.sym(*name);
            let v = match base {
                ConstBase::Lexical => {
                    let mut sc = SlotCache { words: [0; 2] };
                    rt::jd_rt_const_get(th, fr, n, &mut sc)
                }
                ConstBase::Top => rt::jd_rt_const_get_top(th, n),
                ConstBase::Scoped(r) => rt::jd_rt_const_get_from(th, cx.g(*r), n),
            };
            set!(*dst, v)
        }
        Inst::ConstSet { base, name, src } => rt::jd_rt_const_set(th, fr, const_base(cx, *base), cx.sym(*name), cx.g(*src)),
        Inst::SpecialGet { dst, which } => {
            let (k, n) = special(*which);
            set!(*dst, rt::jd_rt_special_get(th, fr, k as _, n as _))
        }
        Inst::SpecialSet { which, src } => {
            let (k, _) = special(*which);
            rt::jd_rt_special_set(th, fr, k as _, cx.g(*src))
        }
        Inst::Send { .. } | Inst::Yield { .. } => unreachable!(),
        Inst::Super { dst, args, blk, flags, zsuper } => {
            let mut fl = call_flags(flags);
            if *zsuper {
                fl |= CALL_ZSUPER;
            }
            let b = match blk {
                None => NIL,
                Some(BlockArg::Pass(r)) => {
                    fl |= CALL_BLOCK_PASS;
                    cx.g(*r)
                }
                Some(BlockArg::Literal(c)) => cx.make_proc(cx.m.lits().func(c.0 as usize), false),
            };
            // keep the block reachable from the native stack
            let bk = [b];
            // yj2: no clone of the explicit-argument list per super
            let zs: Vec<Reg>;
            let args: &[Reg] = if *zsuper && args.is_empty() {
                zs = zsuper_args(cx, &mut fl);
                &zs
            } else {
                args
            };
            let v = cx.with_argv(args,|av| rt::jd_rt_super(th, fr, args.len() as _, av, bk[0], fl));
            std::hint::black_box(&bk);
            set!(*dst, v)
        }
        Inst::MakeProc { dst, func, lambda } => set!(*dst, cx.make_proc(cx.m.lits().func(func.0 as usize), *lambda)),
        Inst::BlockProc(d) => set!(*d, rt::jd_rt_block_proc(th, fr)),
        Inst::Splat { dst, src } => set!(*dst, rt::jd_rt_splat(th, cx.g(*src))),
        Inst::ArrayPush { ary, src } => {
            rt::jd_rt_array_push(th, cx.g(*ary), cx.g(*src));
            NIL
        }
        Inst::ArrayConcat { ary, src } => {
            rt::jd_rt_array_concat(th, cx.g(*ary), cx.g(*src));
            NIL
        }
        Inst::Hash { dst, pairs } => set!(*dst, cx.with_argv(pairs, |av| rt::jd_rt_hash_new(th, pairs.len() as _, av))),
        Inst::HashMerge { hash, src } => rt::jd_rt_hash_merge(th, cx.g(*hash), cx.g(*src)),
        Inst::Range { dst, lo, hi, exclusive } => set!(*dst, rt::jd_rt_range_new(th, cx.g(*lo), cx.g(*hi), *exclusive as _)),
        Inst::StrConcat { dst, parts } => set!(*dst, cx.with_argv(parts, |av| rt::jd_rt_str_concat(th, parts.len() as _, av))),
        Inst::StrToSym { dst, src } => set!(*dst, rt::jd_rt_str_to_sym(th, cx.g(*src))),
        Inst::Regexp { dst, src, opts, site } => set!(*dst, rt::assume::jd_rt_regexp_lit(th, cx.g(*src), ((*site as u64) << 32) | *opts as u64)),
        Inst::RegexpOnceEnter { dst, site } => set!(*dst, rt::assume::jd_rt_regexp_once_enter(th, *site as u64)),
        Inst::RegexpOnceFinish { state, site, src } => {
            rt::assume::jd_rt_regexp_once_finish(th, *site as u64, cx.g(*state), src.map_or(NIL, |r| cx.g(r)));
            NIL
        }
        // cg32: a compact stub is defined by reference (no IFunc until used)
        Inst::DefMethod { dst, name, func } => match cx.m.lits().stub_ref(func.0 as usize) {
            Some(r) => set!(*dst, rt::jd_rt_def_method(th, fr, cx.sym(*name), tramp as JdFn, r)),
            None => {
                let f = cx.m.lits().func(func.0 as usize);
                set!(*dst, rt::jd_rt_def_method(th, fr, cx.sym(*name), code_of(f), &f.meta))
            }
        },
        Inst::DefSingletonMethod { dst, recv, name, func } => match cx.m.lits().stub_ref(func.0 as usize) {
            Some(r) => set!(*dst, rt::jd_rt_def_smethod(th, fr, cx.g(*recv), cx.sym(*name), tramp as JdFn, r)),
            None => {
                let f = cx.m.lits().func(func.0 as usize);
                set!(*dst, rt::jd_rt_def_smethod(th, fr, cx.g(*recv), cx.sym(*name), code_of(f), &f.meta))
            }
        },
        Inst::DefClass { dst, base, name, superclass, body } => {
            let s = match superclass {
                Some(r) => cx.g(*r),
                None => Value::UNDEF,
            };
            let cls = rt::jd_rt_def_class(th, fr, const_base(cx, *base), cx.sym(*name), s);
            if cls.is_undef() {
                return cls;
            }
            set!(*dst, cx.exec_body(cls, *body))
        }
        Inst::DefModule { dst, base, name, body } => {
            let md = rt::jd_rt_def_module(th, fr, const_base(cx, *base), cx.sym(*name));
            if md.is_undef() {
                return md;
            }
            set!(*dst, cx.exec_body(md, *body))
        }
        Inst::SingletonClass { dst, obj, body } => {
            let c = rt::jd_rt_singleton_class(th, cx.g(*obj));
            if c.is_undef() {
                return c;
            }
            set!(*dst, cx.exec_body(c, *body))
        }
        Inst::Alias { new, old } => rt::jd_rt_alias(th, fr, cx.sym(*new), cx.sym(*old)),
        Inst::AliasDyn { new, old } => rt::jd_rt_alias(th, fr, cx.g(*new), cx.g(*old)),
        Inst::GvarAlias { new, old } => {
            rt::jd_rt_gvar_alias(th, cx.sym(*new), cx.sym(*old));
            NIL
        }
        Inst::Undef { name } => rt::jd_rt_undef(th, fr, cx.g(*name)),
        Inst::ExcTake(d) => set!(*d, rt::jd_rt_exc_take(th)),
        Inst::ExcMatch { dst, exc, matcher } => set!(*dst, rt::jd_rt_exc_match(th, cx.g(*exc), cx.g(*matcher))),
        Inst::ErrinfoSet { src } => {
            rt::jd_rt_errinfo_set(th, cx.g(*src));
            NIL
        }
        Inst::PendingSave(d) => {
            let v = rt::jd_rt_pending_save(th);
            cx.s(*d, v);
            NIL
        }
        Inst::PendingRestore { saved } => rt::jd_rt_pending_restore(th, cx.g(*saved)),
        Inst::CatchBreak(d) => set!(*d, rt::jd_rt_catch(th, fr, THROW_BREAK)),
        Inst::Defined { dst, what } => {
            let (k, a, b) = match what {
                DefinedKind::Ivar(s) => (DEFINED_IVAR, cx.sym(*s), NIL),
                DefinedKind::Gvar(s) => (DEFINED_GVAR, cx.sym(*s), NIL),
                DefinedKind::Cvar(s) => (DEFINED_CVAR, cx.sym(*s), NIL),
                DefinedKind::Const(ConstBase::Lexical, s) => (DEFINED_CONST, cx.sym(*s), NIL),
                DefinedKind::Const(ConstBase::Top, s) => (DEFINED_CONST_FROM, Value::UNDEF, cx.sym(*s)),
                DefinedKind::Const(ConstBase::Scoped(r), s) => (DEFINED_CONST_FROM, cx.g(*r), cx.sym(*s)),
                DefinedKind::Method(Some(r), s) => (DEFINED_METHOD, cx.g(*r), cx.sym(*s)),
                DefinedKind::Method(None, s) => (DEFINED_FUNC, cx.self_, cx.sym(*s)),
                DefinedKind::Yield => (DEFINED_YIELD, NIL, NIL),
                DefinedKind::Super => (DEFINED_ZSUPER, NIL, NIL),
            };
            set!(*dst, rt::jd_rt_defined(th, fr, k as _, a, b))
        }
        Inst::IvarGetOf { dst, obj, name } => {
            let mut sc = SlotCache { words: [0; 2] };
            set!(*dst, rt::jd_rt_ivar_get(th, cx.g(*obj), cx.sym(*name), &mut sc))
        }
        Inst::IvarSetOf { obj, name, src } => {
            let mut sc = SlotCache { words: [0; 2] };
            rt::jd_rt_ivar_set(th, cx.g(*obj), cx.sym(*name), cx.g(*src), &mut sc)
        }
        Inst::InlineCheck { dst, .. } | Inst::NewCheck { dst, .. } => {
            cx.s(*dst, Value::FALSE);
            NIL
        }
        // materialisation of a scalar-replaced object (deopt into an OSR
        // program's exit block): allocate, the fields follow as IvarSetOf
        Inst::NewObj { dst, cls } => {
            set!(*dst, unsafe { rt::jd_rt_obj_new_c(th, cx.g(*cls), std::ptr::null_mut()) })
        }
        other => {
            let s = format!("jdruby interpreter: instruction not supported in tier 0: {other:?}");
            rt::jd_rt_not_implemented(th, s.as_ptr(), s.len() as _)
        }
    }
}

/// Implicit-argument `super` (emit.rs `zsuper_args`): the current values of
/// the parameter registers; temporaries go to the scratch area of the
/// register array (on the native stack).
unsafe fn zsuper_args(cx: &Cx, fl: &mut u64) -> Vec<Reg> {
    let th = cx.th;
    let p = &cx.m.prog.funcs[cx.fi].params;
    let pos = p.req + p.opt;
    let mut out: Vec<Reg> = (0..pos).collect();
    let mut next = pos;
    let sc = cx.scratch as Reg;
    if p.rest {
        let rest = next;
        next += 1;
        let a = cx.with_argv(&out, |av| rt::jd_rt_array_new(th, out.len() as _, av));
        cx.s(sc, a);
        rt::jd_rt_array_concat(th, a, cx.g(rest));
        for i in 0..p.post {
            rt::jd_rt_array_push(th, a, cx.g(next + i));
        }
        next += p.post;
        out = vec![sc];
        *fl |= CALL_SPLAT;
    } else {
        out.extend(next..next + p.post);
        next += p.post;
    }
    if !p.kw.is_empty() || p.kwrest {
        let mut pairs = vec![];
        for (i, (name, _)) in p.kw.iter().enumerate() {
            let s = sc + 1 + 2 * i as u32;
            cx.s(s, cx.sym(*name));
            pairs.push(s);
            pairs.push(next + i as u32);
        }
        next += p.kw.len() as u32;
        let h = cx.with_argv(&pairs, |av| rt::jd_rt_hash_new(th, pairs.len() as _, av));
        let s = sc + 1 + 2 * p.kw.len() as u32;
        cx.s(s, h);
        if p.kwrest {
            rt::jd_rt_hash_merge(th, h, cx.g(next));
        }
        if *fl & CALL_SPLAT != 0 {
            rt::jd_rt_array_push(th, cx.g(out[0]), h);
        } else {
            out.push(s);
        }
        *fl |= CALL_KWARGS;
    }
    out
}

/// Debug: number of functions decoded so far in `m`.
pub fn decoded_count(m: &Module) -> usize {
    m.funcs_iter().filter(|f| !f.code.load(Relaxed).is_null()).count()
}

/// Drops the growth slack of the lowered program's vectors (cg17: the HIR
/// is the interpreter's biggest resident structure; lowering pushes, so
/// capacities run up to 2x the lengths). Must run before metas point into
/// its strings.
fn shrink_prog(p: &mut Program) {
    p.funcs.shrink_to_fit();
    // cg26: the per-file side tables grow by push too
    p.lazy.shrink_to_fit();
    p.annots.shrink_to_fit();
    p.def_spans.shrink_to_fit();
    p.def_starts.shrink_to_fit();
    p.file.shrink_to_fit();
    p.symbols.shrink_to_fit();
    p.strings.shrink_to_fit();
    for s in p.strings.iter_mut() {
        s.shrink_to_fit();
    }
    for f in p.funcs.iter_mut() {
        f.name.shrink_to_fit();
        f.env_slots.shrink_to_fit();
        if let Some(p) = std::sync::Arc::get_mut(&mut f.params) {
            p.names.shrink_to_fit();
            p.kw.shrink_to_fit();
        }
        f.blocks.shrink_to_fit();
        for b in f.blocks.iter_mut() {
            b.insts.shrink_to_fit();
            for i in b.insts.iter_mut() {
                match i {
                    Inst::Send { args, .. } | Inst::Super { args, .. } | Inst::Yield { args, .. } => args.shrink_to_fit(),
                    Inst::Array { elems, .. } => elems.shrink_to_fit(),
                    Inst::Hash { pairs, .. } => pairs.shrink_to_fit(),
                    Inst::StrConcat { parts, .. } => parts.shrink_to_fit(),
                    _ => {}
                }
            }
        }
    }
}

/// Every module `load` created (memory accounting, `mem_report`).
static MODS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// Heap bytes of a program (HIR): vectors by capacity, strings by length.
/// An estimate (allocator rounding and `Debug`-only fields ignored).
pub fn prog_bytes(p: &Program) -> usize {
    use std::mem::size_of;
    let mut n = p.file.capacity() + p.funcs.capacity() * size_of::<jdruby_ir::Function>();
    n += p.symbols.capacity() * size_of::<String>() + p.symbols.iter().map(|s| s.capacity()).sum::<usize>();
    n += p.strings.capacity() * size_of::<Vec<u8>>() + p.strings.iter().map(|s| s.capacity()).sum::<usize>();
    n + p.funcs.iter().map(func_bytes).sum::<usize>()
}

/// Heap bytes of one function's HIR (see `prog_bytes`).
fn func_bytes(f: &jdruby_ir::Function) -> usize {
    use std::mem::size_of;
    let mut n = 0;
    {
        n += f.name.capacity() + f.env_slots.capacity() * size_of::<String>();
        n += f.env_slots.iter().map(|s| s.capacity()).sum::<usize>();
        if std::sync::Arc::strong_count(&f.params) == 1 {
            // shared Params (cg30) are counted in the JDMEM params line
            n += size_of::<jdruby_ir::Params>() + f.params.names.capacity() * size_of::<String>() + f.params.names.iter().map(|s| s.capacity()).sum::<usize>() + f.params.kw.capacity() * 8;
        }
        n += f.blocks.capacity() * size_of::<jdruby_ir::Block>();
        for b in &f.blocks {
            n += b.insts.capacity() * size_of::<Inst>();
            for i in &b.insts {
                n += 4 * match i {
                    Inst::Send { args, .. } | Inst::Super { args, .. } | Inst::Yield { args, .. } => args.capacity(),
                    Inst::Array { elems, .. } => elems.capacity(),
                    Inst::Hash { pairs, .. } => pairs.capacity(),
                    Inst::StrConcat { parts, .. } => parts.capacity(),
                    _ => 0,
                };
            }
        }
    }
    n
}

fn code_bytes(c: &Code) -> usize {
    use std::mem::size_of;
    let mut n = c.ops.capacity() * size_of::<Op>() + (c.hand.capacity() + c.starts.capacity()) * 4;
    for o in &c.ops {
        n += match o {
            Op::Send(s) => size_of::<SendOp>() + 4 * s.args.len(),
            Op::Yield(_, y) => size_of::<YieldSite>() + 4 * (y.args.len() + 1),
            Op::Arr(_, a) => 4 * (a.len() + 1),
            Op::IvarGet(..) | Op::IvarSet(..) | Op::ConstLex(..) | Op::ConstTop(..) => size_of::<NamedSc>(),
            Op::ConstScoped(..) => size_of::<ScopedSite>(),
            Op::Str(..) => size_of::<StrLit>(),
            Op::FStr(..) => size_of::<FStrLit>(),
            Op::ReLit(..) => size_of::<ReSite>(),
            Op::Aset(..) => 12,
            Op::FramePush(..) => size_of::<FrameSite>(),
            Op::Gen(_) => size_of::<Inst>(),
            _ => 0,
        };
    }
    n
}

/// yj2 `JDRUBY_TIERSTATS=n` (with JDRUBY_MEM_STATS): the n functions with the
/// most counted calls, their tier state.
fn tier_report(n: usize) -> String {
    let mods = MODS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut v: Vec<(u32, u32, String)> = vec![];
    let (mut tot, mut nbl, mut ncomp, mut ntried) = (0u64, 0usize, 0usize, 0usize);
    for &mp in &mods {
        let m = unsafe { &*(mp as *const Module) };
        if m.is_deopt() {
            continue;
        }
        for f in m.funcs_iter() {
            let c = f.calls.load(Relaxed);
            tot += c as u64;
            let bl = f.bl.load(Relaxed);
            nbl += (bl > 1) as usize;
            ncomp += (f.compiled.load(Relaxed) != 0) as usize;
            ntried += (f.tried.load(Relaxed) != 0) as usize;
            if c > 1000 {
                let pf = &m.prog.funcs[f.fi as usize];
                let st = format!(
                    "{}{}{} {:?} {}:{} {}",
                    if f.compiled.load(Relaxed) != 0 { "C" } else { "-" },
                    if f.tried.load(Relaxed) != 0 { "T" } else { "-" },
                    match bl { 0 => "-", 1 => "x", _ => "B" },
                    pf.kind,
                    m.prog.file.rsplit('/').next().unwrap_or(""),
                    pf.line,
                    pf.name
                );
                v.push((c, f.loops.load(Relaxed), st));
            }
        }
    }
    v.sort_by(|a, b| b.0.cmp(&a.0));
    let mut s = format!(
        "tierstats: calls {tot} baseline {nbl} compiled {ncomp} tried {ntried} threshold {} trace_mask {:#x} promote_rejects tier {} trace {} deopt {} tried {}\n",
        call_threshold(),
        rt::TRACE_MASK.load(Relaxed),
        PROMO_REJ[0].load(Relaxed),
        PROMO_REJ[1].load(Relaxed),
        PROMO_REJ[2].load(Relaxed),
        PROMO_REJ[3].load(Relaxed)
    );
    for (c, l, st) in v.iter().take(n) {
        s += &format!("tierstats {c:>9} loops {l:>8} {st}\n");
    }
    s
}

/// `JDRUBY_MEM_STATS`: what the interpreter keeps, one line.
pub fn mem_report() -> String {
    if let Some(n) = std::env::var("JDRUBY_TIERSTATS").ok().and_then(|v| v.parse::<usize>().ok()) {
        eprintln!("{}", tier_report(n));
    }
    let mods = MODS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (mut ninst, mut nline, mut hir_body, mut ops_body) = (0usize, 0usize, 0usize, 0usize);
    let (mut nf, mut nd, mut hir, mut ops, mut opt, mut meta, mut deopt) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut never, mut never_n) = (0usize, 0usize);
    // never-called HIR of methods / blocks+lambdas / other
    let mut never_kind = [0usize; 3];
    // JDRUBY_MEM_TOP=n: the n files with the most never-called method HIR
    let top_n: usize = std::env::var("JDRUBY_MEM_TOP").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut top: Vec<(usize, String, usize, usize)> = vec![];
    // hir split: Function structs, symbols, strings, blocks+insts, the rest
    // (+ HIR of decoded functions, lazy stubs)
    let mut split = [0usize; 7];
    // ops of functions with tier-2 code installed / with baseline code (cg30)
    let mut ops_split = [0usize; 7];
    for &mp in &mods {
        let m = unsafe { &*(mp as *const Module) };
        if m.is_deopt() {
            continue; // counted as its owner's deopt_hir
        }
        nf += m.nfuncs();
        hir += prog_bytes(&m.prog);
        {
            use std::mem::size_of;
            let p = &m.prog;
            split[0] += p.funcs.capacity() * size_of::<jdruby_ir::Function>();
            split[1] += p.symbols.capacity() * size_of::<String>() + p.symbols.iter().map(|s| s.capacity()).sum::<usize>();
            split[2] += p.strings.capacity() * size_of::<Vec<u8>>() + p.strings.iter().map(|s| s.capacity()).sum::<usize>();
            for (fi, f) in p.funcs.iter().enumerate() {
                let b = f.blocks.capacity() * size_of::<jdruby_ir::Block>() + f.blocks.iter().map(|b| b.insts.capacity() * size_of::<Inst>()).sum::<usize>();
                split[3] += b;
                split[4] += func_bytes(f) - b.min(func_bytes(f));
                if m.func_opt(fi).is_some_and(|g| !g.code.load(Relaxed).is_null()) {
                    split[5] += func_bytes(f); // decoded and still resident
                }
                if p.is_lazy_stub(fi as u32) {
                    split[6] += 1;
                }
            }
        }
        let before = never_kind[0];
        for (fi, f) in m.prog.funcs.iter().enumerate() {
            let i = match m.alias {
                // a lazy def's method runs as its stub (cg24)
                Some((e, a)) if e as usize == fi => Some(unsafe { &*(a as *const IFunc) }),
                _ => m.func_opt(fi),
            };
            // a compact stub never used counts as never called
            if i.is_none_or(|i| i.calls.load(Relaxed) == 0 && i.code.load(Relaxed).is_null() && i.compiled.load(Relaxed) == 0) {
                never += func_bytes(f);
                never_n += 1;
                let k = match f.kind {
                    FuncKind::Method => 0,
                    FuncKind::Block | FuncKind::Lambda => 1,
                    _ => 2,
                };
                never_kind[k] += func_bytes(f);
            }
            if matches!(f.kind, FuncKind::Top | FuncKind::ClassBody) {
                hir_body += func_bytes(f);
                ops_body += m.func_opt(fi).and_then(|g| unsafe { g.code.load(Relaxed).as_ref() }).map_or(0, code_bytes);
            }
            for b in &f.blocks {
                ninst += b.insts.len();
                nline += b.insts.iter().filter(|i| matches!(i, Inst::Line(_))).count();
            }
        }
        if top_n > 0 && never_kind[0] > before {
            top.push((never_kind[0] - before, m.prog.file.clone(), m.prog.lazy.len(), m.prog.funcs.iter().filter(|f| f.kind == FuncKind::Method).count()));
        }
        meta += m.funcs_iter().count() * std::mem::size_of::<IFunc>() + m.syms.capacity() * 8 + std::mem::size_of::<Module>();
        meta += m.fidx.len() * 4 + m.stubs.len() * std::mem::size_of::<StubSlot>();
        for f in m.funcs_iter() {
            if let Some(c) = unsafe { f.code.load(Relaxed).as_ref() } {
                nd += 1;
                ops += code_bytes(c);
                if f.compiled.load(Relaxed) != 0 {
                    ops_split[0] += code_bytes(c);
                } else if f.bl.load(Relaxed) > 1 {
                    ops_split[1] += code_bytes(c);
                }
                use std::mem::size_of;
                ops_split[2] += c.ops.capacity() * size_of::<Op>();
                ops_split[3] += (c.hand.capacity() + c.starts.capacity()) * 4;
                for o in &c.ops {
                    if let Op::Send(s) = o {
                        ops_split[4] += size_of::<SendOp>() + 4 * s.args.len();
                        ops_split[5] += 1;
                    }
                }
                ops_split[6] += c.ops.len();
            }
        }
        if let Some(j) = m.jit.get() {
            meta += std::mem::size_of::<ModJit>();
            if let Some(o) = j.opt.get() {
                opt += prog_bytes(o);
            }
            if let Some(d) = j.dopt.get() {
                deopt += prog_bytes(&d.prog);
            }
            for (_, d) in unsafe { &*j.dosr.get() }.iter().flat_map(|v| v.iter()) {
                deopt += prog_bytes(&d.prog);
            }
        }
    }
    meta += META_ARRAY_BYTES.load(Relaxed);
    let (bn, _, bb, bm) = baseline::stats();
    let mb = |x: usize| x as f64 / 1048576.0;
    eprintln!("JDMEM stub_compact on={} stubs={} materialised={} (slot {}B + 4B index each)", stub_compact_on(), STUB_STATS[0].load(Relaxed), STUB_STATS[1].load(Relaxed), std::mem::size_of::<StubSlot>());
    eprintln!("JDMEM ops_split tier2={:.1} baseline={:.1} opvec={:.1} hand_starts={:.1} sends={:.1} (n {}) ops_n={}", mb(ops_split[0]), mb(ops_split[1]), mb(ops_split[2]), mb(ops_split[3]), mb(ops_split[4]), ops_split[5], ops_split[6]);
    eprintln!(
        "JDMEM hir_split fn_structs={:.1} ({}B each) symbols={:.1} strings={:.1} bodies={:.1} names_args={:.1} decoded_hir={:.1} stubs={} params_shared={}",
        mb(split[0]),
        std::mem::size_of::<jdruby_ir::Function>(),
        mb(split[1]),
        mb(split[2]),
        mb(split[3]),
        mb(split[4]),
        mb(split[5]),
        split[6],
        PARAMS_TAB.lock().map(|t| t.as_ref().map_or(0, |t| t.len())).unwrap_or(0)
    );
    if top_n > 0 {
        top.sort_by(|a, b| b.0.cmp(&a.0));
        for (b, f, l, n) in top.iter().take(top_n) {
            eprintln!("JDMEM never-called methods {:.2} MB in {f} (stubs {l}, methods {n})", mb(*b));
        }
    }
    format!(
        "JDMEM interp modules={} funcs={nf} decoded={nd} insts={ninst} (line {nline}, {}B each; op {}B, sendop {}B, ifunc {}B) hir={:.1} ops={:.1} (top/class bodies: hir {:.1} ops {:.1}) metas={:.1} opt_hir={:.1} deopt_hir={:.1} baseline_funcs={bn} baseline_code={:.1} (mapped {:.1}) never_called={never_n} never_called_hir={:.1} (methods {:.1} blocks {:.1} other {:.1}) relowered={} lazy: dropped={} restored={} file_relowers={} lazydef: stubs={} lowered={} failed={} hir_drop: dropped={} refetched={} refetch_failed={} module={}B",
        mods.len(),
        std::mem::size_of::<Inst>(),
        std::mem::size_of::<Op>(),
        std::mem::size_of::<SendOp>(),
        std::mem::size_of::<IFunc>(),
        mb(hir),
        mb(ops),
        mb(hir_body),
        mb(ops_body),
        mb(meta),
        mb(opt),
        mb(deopt),
        mb(bb),
        mb(bm),
        mb(never),
        mb(never_kind[0]),
        mb(never_kind[1]),
        mb(never_kind[2]),
        RELOWERED.load(Relaxed),
        LAZY_STATS[0].load(Relaxed),
        LAZY_STATS[1].load(Relaxed),
        LAZY_STATS[2].load(Relaxed),
        LAZYDEF_STATS[0].load(Relaxed),
        LAZYDEF_STATS[1].load(Relaxed),
        LAZYDEF_STATS[2].load(Relaxed),
        HIR_DROP_STATS[0].load(Relaxed),
        HIR_DROP_STATS[1].load(Relaxed),
        HIR_DROP_STATS[2].load(Relaxed),
        std::mem::size_of::<Module>()
    )
}

/// `T === v` for a builtin `#:` signature type (`jdruby_ir::DeclTy as u8`);
/// shared by the interpreter and the baseline JIT (`Op::IsType`).
#[inline]
pub(crate) fn is_type(v: Value, t: u8) -> bool {
    use jdruby_ir::DeclTy as D;
    match t {
        x if x == D::Integer as u8 => rt::obj::is_integer(v),
        x if x == D::Float as u8 => rt::obj::is_float(v),
        x if x == D::String as u8 => rt::obj::is_string(v),
        x if x == D::Array as u8 => rt::obj::is_array(v),
        x if x == D::Nil as u8 => v.0 == NIL_BITS,
        _ => true,
    }
}

#[cfg(test)]
mod cg31_tests {
    use super::*;

    /// cg31: the thin register list and the 16-byte op layout.
    #[test]
    fn regs_and_op_layout() {
        let e = Regs::new(&[]);
        assert!(e.is_empty());
        let r = Regs::new(&[3, 1, 4, 1, 5]);
        assert_eq!(&*r, &[3, 1, 4, 1, 5]);
        assert_eq!(r.len(), 5);
        assert_eq!(std::mem::size_of::<Regs>(), 8);
        assert_eq!(std::mem::size_of::<Op>(), 16);
        let v: Vec<Regs> = (0..100u32).map(|n| Regs::new(&(0..n).collect::<Vec<_>>())).collect();
        for (n, r) in v.iter().enumerate() {
            assert_eq!(r.len(), n);
            assert!(r.iter().enumerate().all(|(i, &x)| x == i as u32));
        }
    }
}
