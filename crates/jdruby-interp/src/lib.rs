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

use jdruby_abi::*;
use jdruby_ir::{BlockArg, ConstBase, DefinedKind, FuncKind, Inst, Program, Reg, Special, Term, ThrowKind};
use jdruby_runtime as rt;
use std::cell::{Cell, UnsafeCell};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;

const MAGIC: u64 = 0x4a44_5449_4552_3030;
const PROC_ENV_OFF: usize = std::mem::offset_of!(rt::RProc, env);
const PROC_META_OFF: usize = std::mem::offset_of!(rt::RProc, meta);
const NIL: Value = Value::NIL;
const NOH: u32 = u32::MAX;

// ---------------------------------------------------------------------------
// configuration

/// 0 = interpreter only, 1 = tiered (default: interpret, compile hot code),
/// 2 = compile everything up front (the driver does not use this crate then).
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
    magic: u64,
    module: *const Module,
    fi: u32,
    /// Decoded ops (null until the first call; `release_code` frees those
    /// of run-once bodies when they return).
    code: std::sync::atomic::AtomicPtr<Code>,
    /// Run-once bodies (top level, eval entry, class body): `REL_*`.
    rel: std::sync::atomic::AtomicU8,
    /// Activations of a `REL_ONCE` function now running.
    active: AtomicU32,
    /// Executions of cold send sites of its baseline code (`bl_op_cold`).
    cold: AtomicU32,
    compiled: AtomicUsize,
    calls: AtomicU32,
    loops: AtomicU32,
    /// 1 once a compile was attempted (success or failure).
    tried: AtomicU32,
    osr: UnsafeCell<Vec<(u32, usize)>>,
    /// Deoptimisations of this function's compiled code (ADR-0003).
    deopts: AtomicU32,
    /// 1 once a recompile without typed speculation was requested.
    respec: AtomicU32,
    /// Baseline-tier code of `code()` (`baseline.rs`): 0 = none yet,
    /// 1 = not compilable, else the address of a `baseline::BlFn`.
    bl: AtomicUsize,
    /// Baseline fast entry (a `JdFn` that builds the frame itself; 0 = none):
    /// baseline call sites call it directly instead of `tramp`.
    blx: AtomicUsize,
}
unsafe impl Sync for IFunc {}
unsafe impl Send for IFunc {}

pub struct Module {
    pub prog: Program,
    funcs: Box<[IFunc]>,
    syms: Vec<Value>,
    arrays: Vec<Box<[u64]>>,
    opt: OnceLock<Program>,
    /// Env of the last activation of an Eval-kind entry (binding adoption).
    eval_env: Cell<Value>,
    /// Deopt module (ADR-0003): the interpreter's copy of a program that was
    /// compiled (the optimised program, or an OSR program). It only resumes
    /// deoptimised activations: it never promotes, and every function it
    /// references by index (literal blocks, method and class bodies) is the
    /// owning module's `IFunc` (`lits`), the one compiled code references.
    lits: Cell<*const Module>,
    /// Deopt module of `opt` (the whole-program optimised compile).
    dopt: OnceLock<&'static Module>,
    /// Deopt modules of OSR compiles, by root function.
    dosr: UnsafeCell<Vec<(u32, &'static Module)>>,
    /// Typed speculations of `opt` that failed (function, block, inst).
    bans: UnsafeCell<Vec<(u32, u32, u32)>>,
    /// Held by readers of other functions' bodies off the Ruby thread (the
    /// compiler thread's optimisers) and by `release_hir`.
    hir_lock: std::sync::Mutex<()>,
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
        &self.funcs[e].meta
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
pub fn load(mut prog: Program) -> &'static Module {
    shrink_prog(&mut prog);
    let syms: Vec<Value> = prog.symbols.iter().map(|s| Value(intern(s))).collect();
    let m: &'static mut Module = Box::leak(Box::new(Module {
        prog,
        funcs: Box::new([]),
        syms,
        arrays: vec![],
        opt: OnceLock::new(),
        eval_env: Cell::new(NIL),
        lits: Cell::new(std::ptr::null()),
        dopt: OnceLock::new(),
        dosr: UnsafeCell::new(vec![]),
        bans: UnsafeCell::new(vec![]),
        hir_lock: std::sync::Mutex::new(()),
    }));
    let once = once_bodies(&m.prog);
    let mp = m as *const Module;
    let file = StrRef { ptr: m.prog.file.as_ptr(), len: m.prog.file.len() };
    let mut fs = Vec::with_capacity(m.prog.funcs.len());
    let mut arrays: Vec<Box<[u64]>> = vec![];
    let mut arr = |v: Vec<u64>| -> *const u64 {
        if v.is_empty() {
            return std::ptr::null();
        }
        let b = v.into_boxed_slice();
        let p = b.as_ptr();
        arrays.push(b);
        p
    };
    for (fi, f) in m.prog.funcs.iter().enumerate() {
        let pr = &f.params;
        let perm = kw_perm(pr);
        let kw_names = arr(perm.iter().map(|&i| m.syms[pr.kw[i].0 .0 as usize].0).collect());
        let env_names = arr(f.env_slots.iter().map(|s| intern(s)).collect());
        let param_names = if pr.names.is_empty() || pr.names.len() != pr.slot_count() as usize {
            std::ptr::null()
        } else {
            let mut names = pr.names.clone();
            let kwbase = (pr.req + pr.opt + pr.rest as u32 + pr.post) as usize;
            if kwbase + perm.len() <= names.len() {
                for (j, &k) in perm.iter().enumerate() {
                    names[kwbase + j] = pr.names[kwbase + k].clone();
                }
            }
            arr(names.iter().map(|s| intern(s)).collect())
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
        fs.push(IFunc {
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
                flags: if f.full_env { FUNC_FULL_ENV } else { 0 },
                param_names,
                parent: std::ptr::null(),
            },
            magic: MAGIC,
            module: mp,
            fi: fi as u32,
            code: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
            rel: std::sync::atomic::AtomicU8::new(
                if once[fi] {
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
            calls: AtomicU32::new(0),
            loops: AtomicU32::new(0),
            tried: AtomicU32::new(0),
            osr: UnsafeCell::new(vec![]),
            deopts: AtomicU32::new(0),
            respec: AtomicU32::new(0),
            bl: AtomicUsize::new(0),
            blx: AtomicUsize::new(0),
        });
    }
    m.arrays = arrays;
    m.funcs = fs.into_boxed_slice();
    MODS.lock().unwrap_or_else(|e| e.into_inner()).push(mp as usize);
    // nearest lexical ancestor owning an env (= whose env is env.parent)
    for fi in 0..m.funcs.len() {
        let f = &m.prog.funcs[fi];
        if !matches!(f.kind, FuncKind::Block | FuncKind::Lambda | FuncKind::Eval) {
            continue;
        }
        let mut cur = f.parent;
        while let Some(c) = cur {
            let pf = &m.prog.funcs[c.0 as usize];
            if !pf.env_slots.is_empty() {
                let p = &m.funcs[c.0 as usize].meta as *const FuncMeta;
                m.funcs[fi].meta.parent = p;
                break;
            }
            cur = pf.parent;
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
    NEXT.with(|n| n.set(&m.funcs[e]));
    (tramp as JdFn, &m.funcs[e].meta)
}

/// Runs the entry function of `m` (loader, eval) and returns its result and,
/// for Eval-kind entries, the env it created (`Value(0)` if none).
pub unsafe fn run_entry(m: &'static Module, th: *mut ThreadHead, self_: Value, data: Value) -> (Value, Value) {
    let e = m.prog.entry.map(|e| e.0 as usize).unwrap_or(0);
    m.eval_env.set(Value(0));
    let r = enter(&m.funcs[e], th, self_, 0, std::ptr::null(), NIL, data);
    (r, m.eval_env.get())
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
    args: Box<[R]>,
    blk: Blk,
    flags: u64,
    cc: UnsafeCell<CallCache>,
    /// Baseline code only: the entry `cc` held before its last refill (a
    /// second way for sites that see two receiver classes).
    cc2: UnsafeCell<CallCache>,
}

enum Op {
    Imm(R, Value),
    SelfV(R),
    Mov(R, R),
    Str(R, *const u8, usize, u64),
    /// hops == NOH: own env (depth 0); else `outer` followed `hops` parents.
    EnvGet(R, u32, u32),
    EnvSet(u32, u32, R),
    IvarGet(R, Value, Box<UnsafeCell<SlotCache>>),
    IvarSet(Value, R, Box<UnsafeCell<SlotCache>>),
    ConstLex(R, Value, Box<UnsafeCell<SlotCache>>),
    Send(Box<SendOp>),
    Bin(BinK, R, R, R),
    Aset(R, R, R, R),
    Yield(R, Box<[R]>, u64),
    Arr(R, Box<[R]>),
    Not(R, R),
    IsNil(R, R),
    Line(u32),
    Poll,
    /// Inlined-callee virtual frames (only met in resumed compiled code).
    FrameSet(u32),
    FramePush(u32, *const IFunc, R, R),
    Gen(Box<Inst>),
    Jump(u32),
    Br(R, u32, u32),
    BrUndef(R, u32, u32),
    Ret(R),
    Raise(R),
    Throw(u64, R),
    Prop,
}

struct Code {
    ops: Vec<Op>,
    /// Handler pc per op (NOH = leave the function).
    hand: Vec<u32>,
    /// pc of the first op of each block.
    starts: Vec<u32>,
    nregs: usize,
    /// Registers + bound-argument area + zsuper scratch.
    nslots: usize,
}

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
fn zero_sc() -> Box<UnsafeCell<SlotCache>> {
    Box::new(UnsafeCell::new(SlotCache { words: [0; 2] }))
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

fn decode(m: &Module, fi: usize) -> Code {
    let p = &m.prog;
    let f = &p.funcs[fi];
    let mut starts = Vec::with_capacity(f.blocks.len());
    let mut n = 0u32;
    for b in &f.blocks {
        starts.push(n);
        n += b.insts.len() as u32 + 1;
    }
    let st = |b: jdruby_ir::BlockId| starts[b.0 as usize];
    let mut ops = Vec::with_capacity(n as usize);
    let mut hand = Vec::with_capacity(n as usize);
    let mut kwmax = 0usize;
    for b in &f.blocks {
        let h = b.handler.map(st).unwrap_or(NOH);
        for i in &b.insts {
            let op = match i {
                Inst::Nil(d) => Op::Imm(*d, NIL),
                Inst::True(d) => Op::Imm(*d, Value::TRUE),
                Inst::False(d) => Op::Imm(*d, Value::FALSE),
                Inst::SelfVal(d) => Op::SelfV(*d),
                Inst::Int(d, x) if Value::fixable(*x) => Op::Imm(*d, Value::fixnum(*x)),
                Inst::Sym(d, s) => Op::Imm(*d, m.syms[s.0 as usize]),
                Inst::Float(d, x) if Value::flonum(*x).is_some() => Op::Imm(*d, Value::flonum(*x).unwrap()),
                Inst::Str { dst, s, binary, frozen } => {
                    let b = &p.strings[s.0 as usize];
                    Op::Str(*dst, b.as_ptr(), b.len(), (*binary as u64) | ((*frozen as u64) << 1))
                }
                Inst::Move { dst, src } => Op::Mov(*dst, *src),
                Inst::EnvGet { dst, depth, slot } => Op::EnvGet(*dst, env_hops(p, fi, *depth), *slot),
                Inst::EnvSet { depth, slot, src } => Op::EnvSet(env_hops(p, fi, *depth), *slot, *src),
                Inst::IvarGet { dst, name } => Op::IvarGet(*dst, m.syms[name.0 as usize], zero_sc()),
                Inst::IvarSet { name, src } => Op::IvarSet(m.syms[name.0 as usize], *src, zero_sc()),
                Inst::ConstGet { dst, base: ConstBase::Lexical, name } => {
                    Op::ConstLex(*dst, m.syms[name.0 as usize], zero_sc())
                }
                Inst::Send { dst, recv, name, args, blk, flags } => {
                    let nm = p.symbols[name.0 as usize].as_str();
                    let plain = blk.is_none() && !flags.splat && !flags.kwargs;
                    if let (Some(k), true) = (op_kind(nm, args.len()), plain) {
                        Op::Bin(k, *dst, *recv, args[0])
                    } else if nm == "[]=" && args.len() == 2 && plain {
                        Op::Aset(*dst, *recv, args[0], args[1])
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
                            Some(BlockArg::Literal(c)) => Blk::Lit(&m.lits().funcs[c.0 as usize]),
                        };
                        Op::Send(Box::new(SendOp {
                            dst: *dst,
                            recv: *recv,
                            name: m.syms[name.0 as usize],
                            args: args.clone().into_boxed_slice(),
                            blk,
                            flags: fl,
                            cc: zero_cc(),
                            cc2: zero_cc(),
                        }))
                    }
                }
                Inst::Yield { dst, args, flags } => Op::Yield(*dst, args.clone().into_boxed_slice(), call_flags(flags)),
                Inst::Array { dst, elems } => Op::Arr(*dst, elems.clone().into_boxed_slice()),
                Inst::Not { dst, src } => Op::Not(*dst, *src),
                Inst::IsNil { dst, src } => Op::IsNil(*dst, *src),
                Inst::Line(n) => Op::Line(*n),
                Inst::Poll => Op::Poll,
                Inst::FrameSet { slot } => Op::FrameSet(slot.unwrap_or(NOH)),
                Inst::FramePush { slot, func, recv, data } => {
                    Op::FramePush(*slot, &m.lits().funcs[func.0 as usize], *recv, *data)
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
    Code { ops, hand, starts, nregs, nslots }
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
            Ok(_) => unsafe { &*b },
            Err(cur) => {
                drop(unsafe { Box::from_raw(b) });
                unsafe { &*cur }
            }
        }
    }
    fn module(&self) -> &'static Module {
        unsafe { &*self.module }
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
            f = *((data.0 as *const u8).add(ME_META_OFFSET) as *const *const IFunc);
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
    if c != 0 && rt::TRACE_MASK.load(Relaxed) == 0 {
        let cf: JdFn = std::mem::transmute(c);
        return cf(th, self_, argc, argv, blk, data);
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
            REL_HIR_RELEASED => {
                let m = f.module();
                eprintln!(
                    "jdruby: internal error: run-once body {} ({}:{}) entered again",
                    m.prog.funcs[f.fi as usize].name, m.prog.file, f.meta.line
                );
                std::process::abort()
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
            f.rel.store(if st == REL_ONCE { REL_RELEASED } else { REL_HIR_RELEASED }, Relaxed);
            // baseline code embeds addresses of these ops: compile again if needed
            f.bl.store(0, Relaxed);
            (f.code.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::AcqRel), st == REL_ONCE_HIR)
        } else {
            (std::ptr::null_mut(), false)
        }
    };
    if !dead.is_null() {
        drop(Box::from_raw(dead));
    }
    if hir && hir_release_on() {
        release_hir(f);
    }
    r
}

const REL_ONCE_HIR: u8 = 3;
const REL_HIR_RELEASED: u8 = 4;

/// `JDRUBY_KEEP_HIR=1`: keep the HIR of run-once bodies (A/B switch).
fn hir_release_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var_os("JDRUBY_KEEP_HIR").is_none())
}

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
    let fp = &m.prog.funcs[f.fi as usize] as *const jdruby_ir::Function as *mut jdruby_ir::Function;
    let r0: jdruby_ir::Reg = 0;
    let stub = vec![Block { insts: vec![Inst::Nil(r0)], term: Term::Return(r0), handler: None }];
    let old = std::mem::replace(&mut (*fp).blocks, stub);
    if (*fp).nregs == 0 {
        (*fp).nregs = 1;
    }
    drop(old);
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
    let n = code.nslots;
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

/// TracePoint/Coverage switched on (`on`) or off (runtime trace hook):
/// compiled methods fire no events, so while tracing their method entries
/// go back to the interpreter; when tracing ends they get their code again.
/// (Frames already running compiled code finish there.)
pub fn trace_changed(on: bool) {
    if TRAMPED.swap(on, Relaxed) == on {
        return;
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
    let addrs: Vec<(usize, u64)> = m.funcs.iter().enumerate().map(|(k, x)| (k, &x.meta as *const FuncMeta as u64)).collect();
    // the optimisers read every body of m.prog: no run-once body is
    // released meanwhile (`release_hir`)
    let _hir = m.hir_lock.lock().unwrap_or_else(|e| e.into_inner());
    // OSR enters a block of the interpreted (unoptimised) function: its
    // registers and blocks must be the interpreter's.
    if j.osr.is_some() {
        let prog = (h.optimize_osr)(&m.prog, f.fi as usize);
        return (h.compile)(&prog, f.fi as usize, j.osr.map(|b| (b as usize, m.prog.funcs[f.fi as usize].nregs)), &addrs, &[]);
    }
    let prog = m.opt.get_or_init(|| (h.optimize)(&m.prog));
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
                        rt::me_replace_code(&f.meta, tramp as JdFn, unsafe { std::mem::transmute::<usize, JdFn>(fa) });
                    }
                }
                if let Some(bb) = d.job.osr {
                    let tab = unsafe { &mut *f.osr.get() };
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
                    let tab = unsafe { &mut *f.osr.get() };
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

/// Requests compilation of `f` (once). True when compiled code is installed
/// already (synchronous mode).
fn promote(f: &'static IFunc) -> bool {
    // no promotion while tracing (TracePoint): compiled code fires no events
    if cur_tier() != 1 || HOOKS.get().is_none() || f.module().is_deopt() || rt::TRACE_MASK.load(Relaxed) != 0 || f.tried.swap(1, Relaxed) != 0 {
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
        if hops == NOH {
            return self.myenv;
        }
        let mut e = self.outer;
        for _ in 0..hops {
            e = *((e.0 as *const u8).add(ENV_PARENT_OFFSET) as *const Value);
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
        &self.m.lits().funcs[body.0 as usize]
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
    let th = cx.th;
    let recv = cx.g(s.recv);
    let blk = match s.blk {
        Blk::None => NIL,
        Blk::Pass(r) => cx.g(r),
        Blk::Lit(f) => cx.make_proc(f, false),
    };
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
                    return func(th, recv, s.args.len(), av, blk, Value(w[2]));
                }
            }
        }
        rt::jd_rt_send(th, recv, s.name, s.args.len(), av, blk, s.flags, cc)
    })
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
    if bound && !pf.env_slots.is_empty() {
        cx.myenv = rt::jd_rt_env_new(th, outer, pf.env_slots.len() as _);
        (*fr).env = cx.myenv;
        if pf.kind == FuncKind::Eval {
            m.eval_env.set(cx.myenv);
        }
    }
    // TracePoint :call/:b_call/:class and their exits (one relaxed load when off)
    let tev = if bound && rt::TRACE_MASK.load(Relaxed) != 0 { trace_events(pf.kind) } else { (0, 0) };
    let r = if tev.0 != 0 && rt::jd_rt_trace(th, tev.0, fr, NIL).is_undef() {
        UNDEF_EXIT
    } else if bound {
        match f.bl.load(Relaxed) {
            0 | 1 => run(f, code, &mut cx, 0),
            b => std::mem::transmute::<usize, baseline::BlFn>(b)(&mut cx, 0),
        }
    } else {
        UNDEF_EXIT
    };
    let r = if tev.1 != 0 && !cx.osr_done {
        let rv = if r.0 == UNDEF_EXIT.0 || r.is_undef() { NIL } else { r };
        (*th).frame = fr;
        if rt::jd_rt_trace(th, tev.1, fr, rv).is_undef() { UNDEF_EXIT } else { r }
    } else {
        r
    };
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
            let h = code.hand[pc - 1];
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
            Op::Str(d, p, n, fl) => {
                let v = rt::jd_rt_str_new(th, *p, *n as _, *fl);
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
            Op::IvarGet(d, name, sc) => {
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
            Op::IvarSet(name, src, sc) => {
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
            Op::ConstLex(d, name, sc) => {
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
            Op::Aset(d, a, i, v) => {
                let r = chk!(rt::jd_rt_op_aset(th, cx.g(*a), cx.g(*i), cx.g(*v)));
                cx.s(*d, r)
            }
            Op::Yield(d, args, fl) => {
                let v = chk!(cx.with_argv(args, |av| rt::jd_rt_yield(th, cx.fr, args.len() as _, av, *fl)));
                cx.s(*d, v)
            }
            Op::Arr(d, elems) => {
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
            Op::Line(n) => {
                (*cx.fr).line = *n;
                if rt::trace_on(rt::trace_ev::LINE) {
                    chk!(rt::jd_rt_trace(th, rt::trace_ev::LINE, cx.fr, NIL));
                }
            }
            Op::Poll => {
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
            Op::FramePush(s, func, recv, data) => {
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
                let t = *t as usize;
                if t < pc {
                    if back_edge(f) {
                        if let Some(v) = osr(f, code, cx, t) {
                            return v;
                        }
                    }
                    // baseline tier: continue this activation in its code
                    if f.loops.load(Relaxed) == baseline::loop_threshold() && !cx.osr_done {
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
                    if f.loops.load(Relaxed) == baseline::loop_threshold() && !cx.osr_done {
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
    if f.module().is_deopt() || rt::TRACE_MASK.load(Relaxed) != 0 {
        return None;
    }
    let bb = code.starts.binary_search(&(pc as u32)).ok()?;
    let tab = &mut *f.osr.get();
    let addr = match tab.iter().find(|x| x.0 == bb as u32) {
        Some(x) => x.1,
        None => {
            HOOKS.get()?;
            tab.push((bb as u32, OSR_PENDING));
            submit(Job { f, osr: Some(bb as u32), nospec: false, ban: vec![], t0: std::time::Instant::now() });
            let tab = &*f.osr.get();
            tab.iter().find(|x| x.0 == bb as u32).map(|x| x.1).unwrap_or(0)
        }
    };
    if addr == 0 || addr == OSR_PENDING {
        return None;
    }
    type OsrFn = unsafe extern "C" fn(*mut ThreadHead, Value, *mut Value, Value, Value, *mut Frame) -> Value;
    let of: OsrFn = std::mem::transmute(addr);
    let fr = cx.fr;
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
        for f in d.funcs.iter() {
            f.rel.store(REL_NEVER, Relaxed); // resumed activations use their ops
        }
        d
    };
    if root == 0 {
        return m.dopt.get_or_init(|| mk(m.opt.get().expect("deopt without an optimised program").clone()));
    }
    let tab = unsafe { &mut *m.dosr.get() };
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
    let bans = &mut *m.bans.get();
    if !bans.contains(&(f.fi, b, i)) {
        bans.push((f.fi, b, i));
    }
    if f.respec.fetch_add(1, Relaxed) < 3 {
        if tier_log() {
            eprintln!("jdruby tier: recompiling {} without the failing speculations {bans:?}", m.prog.funcs[f.fi as usize].name);
        }
        submit(Job { f, osr: None, nospec: true, ban: bans.clone(), t0: std::time::Instant::now() });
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
    let df = &dm.funcs[f.fi as usize];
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
        let bans = &mut *m.bans.get();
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
                if me.meta == &f.meta as *const FuncMeta && me.func as usize != tramp as usize {
                    return me.func as usize;
                }
            }
            f.compiled.load(Relaxed)
        };
        if why == DEOPT_ASSUME && !bans.contains(&noassume) && f.respec.fetch_add(1, Relaxed) < 3 {
            // an assumption of the unit broke (its invalid word / an
            // operator bit is set): recompile it as guarded code
            bans.push(noassume);
            f.compiled.store(entry_code(f), Relaxed);
            if tier_log() {
                eprintln!("jdruby tier: recompiling {} as guarded code (assumption broken)", m.prog.funcs[f.fi as usize].name);
            }
            submit(Job { f, osr: None, nospec: true, ban: bans.clone(), t0: std::time::Instant::now() });
        } else if n == GUARD_LIMIT && why == DEOPT_GUARD && f.respec.fetch_add(1, Relaxed) < 3 {
            // typed speculations keep failing: recompile without them
            if tier_log() {
                eprintln!("jdruby tier: recompiling {} without the failing speculations {bans:?}", m.prog.funcs[f.fi as usize].name);
            }
            submit(Job { f, osr: None, nospec: true, ban: bans.clone(), t0: std::time::Instant::now() });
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
                Some(BlockArg::Literal(c)) => cx.make_proc(&cx.m.lits().funcs[c.0 as usize], false),
            };
            // keep the block reachable from the native stack
            let bk = [b];
            let args: Vec<Reg> = if *zsuper && args.is_empty() { zsuper_args(cx, &mut fl) } else { args.clone() };
            let v = cx.with_argv(&args, |av| rt::jd_rt_super(th, fr, args.len() as _, av, bk[0], fl));
            std::hint::black_box(&bk);
            set!(*dst, v)
        }
        Inst::MakeProc { dst, func, lambda } => set!(*dst, cx.make_proc(&cx.m.lits().funcs[func.0 as usize], *lambda)),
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
        Inst::Regexp { dst, src, opts } => set!(*dst, rt::jd_rt_regexp_new(th, cx.g(*src), *opts as _)),
        Inst::DefMethod { dst, name, func } => {
            let f = &cx.m.lits().funcs[func.0 as usize];
            set!(*dst, rt::jd_rt_def_method(th, fr, cx.sym(*name), code_of(f), &f.meta))
        }
        Inst::DefSingletonMethod { dst, recv, name, func } => {
            let f = &cx.m.lits().funcs[func.0 as usize];
            set!(*dst, rt::jd_rt_def_smethod(th, fr, cx.g(*recv), cx.sym(*name), code_of(f), &f.meta))
        }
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
    m.funcs.iter().filter(|f| !f.code.load(Relaxed).is_null()).count()
}

/// Drops the growth slack of the lowered program's vectors (cg17: the HIR
/// is the interpreter's biggest resident structure; lowering pushes, so
/// capacities run up to 2x the lengths). Must run before metas point into
/// its strings.
fn shrink_prog(p: &mut Program) {
    p.funcs.shrink_to_fit();
    p.symbols.shrink_to_fit();
    p.strings.shrink_to_fit();
    for s in p.strings.iter_mut() {
        s.shrink_to_fit();
    }
    for f in p.funcs.iter_mut() {
        f.name.shrink_to_fit();
        f.env_slots.shrink_to_fit();
        f.params.names.shrink_to_fit();
        f.params.kw.shrink_to_fit();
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
        n += f.params.names.capacity() * size_of::<String>() + f.params.names.iter().map(|s| s.capacity()).sum::<usize>();
        n += f.params.kw.capacity() * 8 + f.blocks.capacity() * size_of::<jdruby_ir::Block>();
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
            Op::Yield(_, a, _) | Op::Arr(_, a) => 4 * a.len(),
            Op::IvarGet(..) | Op::IvarSet(..) | Op::ConstLex(..) => size_of::<SlotCache>(),
            Op::Gen(_) => size_of::<Inst>(),
            _ => 0,
        };
    }
    n
}

/// `JDRUBY_MEM_STATS`: what the interpreter keeps, one line.
pub fn mem_report() -> String {
    let mods = MODS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (mut ninst, mut nline, mut hir_body, mut ops_body) = (0usize, 0usize, 0usize, 0usize);
    let (mut nf, mut nd, mut hir, mut ops, mut opt, mut meta, mut deopt) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    for &mp in &mods {
        let m = unsafe { &*(mp as *const Module) };
        if m.is_deopt() {
            continue; // counted as its owner's deopt_hir
        }
        nf += m.funcs.len();
        hir += prog_bytes(&m.prog);
        for (fi, f) in m.prog.funcs.iter().enumerate() {
            if matches!(f.kind, FuncKind::Top | FuncKind::ClassBody) {
                hir_body += func_bytes(f);
                ops_body += unsafe { m.funcs[fi].code.load(Relaxed).as_ref() }.map_or(0, code_bytes);
            }
            for b in &f.blocks {
                ninst += b.insts.len();
                nline += b.insts.iter().filter(|i| matches!(i, Inst::Line(_))).count();
            }
        }
        meta += m.funcs.len() * std::mem::size_of::<IFunc>() + m.syms.capacity() * 8;
        meta += m.arrays.iter().map(|a| a.len() * 8).sum::<usize>();
        for f in m.funcs.iter() {
            if let Some(c) = unsafe { f.code.load(Relaxed).as_ref() } {
                nd += 1;
                ops += code_bytes(c);
            }
        }
        if let Some(o) = m.opt.get() {
            opt += prog_bytes(o);
        }
        if let Some(d) = m.dopt.get() {
            deopt += prog_bytes(&d.prog);
        }
        for (_, d) in unsafe { &*m.dosr.get() } {
            deopt += prog_bytes(&d.prog);
        }
    }
    let (bn, _, bb, bm) = baseline::stats();
    let mb = |x: usize| x as f64 / 1048576.0;
    format!(
        "JDMEM interp modules={} funcs={nf} decoded={nd} insts={ninst} (line {nline}, {}B each; op {}B, sendop {}B, ifunc {}B) hir={:.1} ops={:.1} (top/class bodies: hir {:.1} ops {:.1}) metas={:.1} opt_hir={:.1} deopt_hir={:.1} baseline_funcs={bn} baseline_code={:.1} (mapped {:.1})",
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
        mb(bm)
    )
}
