//! Baseline tier (ADR-0004 draft): a template JIT from the interpreter's
//! decoded ops (`Code`) to x86-64, compiled synchronously after
//! `JDRUBY_BASELINE_CALLS` (default 30) calls of a function.
//!
//! The generated function replaces only `run`'s op loop: `exec` still builds
//! the frame, binds arguments, creates the env, fires call/return trace
//! events and unlinks the frame, and the code works on the same `Cx` and the
//! same native-stack register array. So GC root scanning (registers are in
//! that array; machine registers only carry values between a load and the
//! next store), backtraces (`Line` stores the frame line), exceptions (an
//! op's handler is a label; no handler = leave like `run` does), OSR (a
//! backward branch calls `back_edge`/`osr` like `run`) and LLVM promotion
//! (counters in `enter`; compiled code replaces the trampoline as before)
//! are unchanged.
//!
//! Inline: Imm, SelfV, Mov, IsNil, Not, Line, Poll, Branch/Jump/Return,
//! EnvGet/EnvSet (+ barrier call), IvarGet/IvarSet through the SlotCache,
//! ConstLex hits, Array literals of 1..=16 elements (TLAB bump, as emit.rs
//! `ary_new_inline`), and behind the redefinition flags: fixnum `+ - * / % <
//! <= > >= == !=`, Float `+ - * /` (flonum with flonum/fixnum, either side)
//! and `< <= > >=` (two flonums), Array#[] / []= (plain Array, fixnum
//! index). Sends without splat/kwargs/&blk/literal block: class check
//! against the site's CallCache and a second way (`SendOp::cc2`), then
//! Integer#& | ^ >> on fixnums when the entry is the builtin, attr_reader /
//! attr_writer through the entry's SlotCache, or a direct call of the
//! cached code; a callee with baseline code and a fast entry (methods with
//! positional parameters only and no env, `fast_entry_ok`) is entered
//! there: it builds the frame, `Cx` and registers itself (`fast_entry`)
//! instead of tramp -> enter -> run_n -> exec. Yield calls jd_rt_yield and
//! other Bin ops their runtime operator directly. Every other op, and the
//! remaining slow paths, call `bl_op`, which executes that one op exactly
//! like `run` (returns 0 when it raised). Deopt modules (FrameSet/FramePush)
//! are never compiled here.
//!
//! `JDRUBY_BASELINE=0` disables the tier; `JDRUBY_BLLOG=1` logs compiles
//! (`=2` also the op kinds); `JDRUBY_BLPROF=1` counts the ops that went
//! through `bl_op`, by kind and send name (printed at exit).

use super::*;
use jdruby_baseline::x64::Reg as MReg;
use jdruby_baseline::x64::{Asm, Cc, Label, R10, R11, R12, R13, R14, R15, R8, R9, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};

// yj1: side exits + exit profile for `JDRUBY_BBV=1` (sibling file, declared
// here so lib.rs stays untouched)
#[path = "bbv_exit.rs"]
mod bbv_exit;

/// `run` at a backward branch: this activation side-exited from baseline
/// code (`JDRUBY_BBV=1`) and goes back into it now (true once per exit).
#[inline]
pub fn reenter(cx: &Cx) -> bool {
    bbv_exit::take_reenter(cx)
}

/// yj1 (`JDRUBY_BBV=1`): what straight-line code since the last join point
/// has proved, like YJIT's `Context` (yjit/src/core.rs: per-temp/local
/// `Type`), restricted to the register file: `fix[r]` = register r holds a
/// fixnum. `arith`/`cmp`: the REDEF_INT_* flag was tested since the join
/// (no op that can run Ruby code ran since). Reset at every join point
/// (branch target, handler, loop head) and by every op not modelled here,
/// so no rejoining slow path can invalidate it: guards side-exit instead.
struct Ctx {
    fix: Vec<bool>,
    arith: bool,
    cmp: bool,
}
impl Ctx {
    fn clear(&mut self) {
        self.fix.iter_mut().for_each(|b| *b = false);
        self.arith = false;
        self.cmp = false;
    }
    fn fix(&self, r: R) -> bool {
        self.fix.get(r as usize).copied().unwrap_or(false)
    }
    fn set(&mut self, r: R, v: bool) {
        if let Some(b) = self.fix.get_mut(r as usize) {
            *b = v;
        }
    }
}

/// `pc0` = 0 (function start) or the pc of a loop header (the target of a
/// backward branch): an interpreted activation moves into baseline code
/// there (`enter_loop`), with its registers and frame as they are.
pub type BlFn = unsafe extern "C" fn(cx: *mut Cx, pc0: u64) -> Value;

/// `bl_back`: no OSR happened, continue the loop.
const CONT: u64 = 0x7fff_ffff_ffff_fff0;

/// Loop back edges (summed over activations) after which a running
/// interpreted activation moves into baseline code (`JDRUBY_BASELINE_LOOPS`).
pub fn loop_threshold() -> u32 {
    static T: OnceLock<u32> = OnceLock::new();
    *T.get_or_init(|| if enabled() { env_u32("JDRUBY_BASELINE_LOOPS", 100).max(1) } else { u32::MAX })
}

/// `run` at a backward branch to `target` after `loop_threshold()` back
/// edges: the baseline code to continue in, compiling it first if needed.
#[inline(never)]
pub fn enter_loop(f: &'static IFunc) -> Option<BlFn> {
    if f.bl.load(Relaxed) == 0 {
        compile_as(f, false);
    }
    match f.bl.load(Relaxed) {
        0 | 1 => None,
        b => Some(unsafe { std::mem::transmute::<usize, BlFn>(b) }),
    }
}

fn enabled() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| jdruby_baseline::supported() && std::env::var("JDRUBY_BASELINE").as_deref() != Ok("0"))
}

/// Calls of a function before its baseline compile (u32::MAX = off).
pub fn threshold() -> u32 {
    static T: OnceLock<u32> = OnceLock::new();
    *T.get_or_init(|| if enabled() { env_u32("JDRUBY_BASELINE_CALLS", 30).max(1) } else { u32::MAX })
}

fn bl_log() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var_os("JDRUBY_BLLOG").is_some())
}

static NS: AtomicUsize = AtomicUsize::new(0);
static NFN: AtomicUsize = AtomicUsize::new(0);

/// `(functions compiled, total compile ns, code bytes, mapped bytes)`.
pub fn stats() -> (usize, usize, usize, usize) {
    let s = jdruby_baseline::stats();
    (NFN.load(Relaxed), NS.load(Relaxed), s.bytes, s.mapped)
}

/// Compiles `f` once (no-op when already tried or not eligible).
pub fn compile(f: &'static IFunc) {
    compile_as(f, true)
}

/// `warm`: the caches of the sends already ran (a call-count compile); a
/// loop-entry compile of a long activation keeps every path (cold sites
/// there would stay slow for the rest of that activation).
fn compile_as(f: &'static IFunc, warm: bool) {
    if f.bl.load(Relaxed) != 0 {
        return;
    }
    f.bl.store(1, Relaxed);
    if cur_tier() == 0 || f.module().is_deopt() {
        return;
    }
    let t0 = std::time::Instant::now();
    let code = f.code();
    let Some((bytes, fast)) = translate(f, code, warm) else { return };
    let Some(addr) = jdruby_baseline::install(&bytes) else { return };
    if jdruby_baseline::perf_map_on() {
        let m = f.module();
        let pf = &m.prog.funcs[f.fi as usize];
        jdruby_baseline::perf_map(addr, bytes.len(), &format!("bl:{} ({}:{})", pf.name, m.prog.file, pf.line));
    }
    if let Some(off) = fast {
        f.blx.store(addr + off, Relaxed);
    }
    let ns = t0.elapsed().as_nanos() as usize;
    NS.fetch_add(ns, Relaxed);
    NFN.fetch_add(1, Relaxed);
    if bl_log() {
        let m = f.module();
        eprintln!(
            "jdruby baseline: {} ({}:{}) {} ops -> {} bytes in {:.1} us",
            m.prog.funcs[f.fi as usize].name,
            m.prog.file,
            m.prog.funcs[f.fi as usize].line,
            code.ops.len(),
            bytes.len(),
            ns as f64 / 1e3
        );
        if std::env::var("JDRUBY_BLLOG").as_deref() == Ok("2") {
            let names: Vec<&str> = code.ops.iter().map(op_name).collect();
            eprintln!("  ops: {}", names.join(" "));
        }
    }
    f.bl.store(addr, Relaxed);
}

/// Op kind for `JDRUBY_BLLOG=2` (`*` = runs through `bl_op` always).
fn op_name(o: &Op) -> &'static str {
    match o {
        Op::Imm(..) => "Imm",
        Op::SelfV(..) => "Self",
        Op::Mov(..) => "Mov",
        Op::Str(..) => "Str*",
        Op::FStr(..) => "FStr",
        Op::ReLit(..) => "ReLit*",
        Op::EnvGet(..) => "EnvGet*",
        Op::EnvSet(..) => "EnvSet*",
        Op::IvarGet(..) => "IvarGet",
        Op::IvarSet(..) => "IvarSet",
        Op::ConstLex(..) => "Const*",
        Op::ConstTop(..) => "ConstTop",
        Op::ConstScoped(..) => "ConstScoped",
        Op::Send(s) if inline_send(s) => "Send",
        Op::Send(_) => "Send*",
        Op::Bin(..) => "Bin",
        Op::Aset(..) => "Aset*",
        Op::Yield(..) => "Yield*",
        Op::Arr(..) => "Arr*",
        Op::Not(..) => "Not",
        Op::IsNil(..) => "IsNil",
        Op::IsType(..) => "IsType",
        Op::Line(..) => "Line",
        Op::Position(..) => "Position",
        Op::Coverage(..) => "Coverage*",
        Op::Poll => "Poll",
        Op::FrameSet(..) | Op::FramePush(..) => "Frame*",
        Op::Gen(..) => "Gen*",
        Op::Jump(..) => "Jump",
        Op::Br(..) => "Br",
        Op::BrUndef(..) => "BrUndef",
        Op::Ret(..) => "Ret",
        Op::Raise(..) => "Raise*",
        Op::Throw(..) => "Throw*",
        Op::Prop => "Prop",
    }
}

// Register roles in generated code (callee-saved: survive helper calls).
const REGS: MReg = RBX; // cx.regs
const CX: MReg = R12; // cx
const TH: MReg = R13; // cx.th

fn rd(r: R) -> i32 {
    (r as i32) * 8
}

// Shared constants (cg17, code-size diet): generated code keeps
// `GLOB.tab + 128` in r14 (callee-saved, set by the prologue) and reaches
// the addresses every function needs as `[r14 + disp8]` (4-byte loads and
// `call [r14+d]` instead of 10-byte immediates + `call rax`); r15 = the
// function's ops (slow paths pass `&ops[pc]` as `lea rsi, [r15 + d]`).
const G: MReg = R14;
const OPS: MReg = R15;
const G_REDEF: usize = 0; // pointer to the redefinition flags
const G_TRACE: usize = 1; // pointer to TRACE_MASK
const G_SERIAL: usize = 2; // pointer to the method serial
const G_CSERIAL: usize = 3; // pointer to the constant serial
const G_CORE: usize = 4; // core class table
const G_BLOP: usize = 5;
const G_TRAMP: usize = 6;
const G_WB: usize = 7;
const G_WBS: usize = 8;
const G_YIELD: usize = 9;
const G_FLOATNEW: usize = 10;
const G_BLBACK: usize = 11;
const G_CLSIMM: usize = 12; // stub: rax = class of immediate rsi (clobbers rdx)
const G_CCSHIFT: usize = 13; // stub: cc (r10 - CC2_DELTA) -> cc2 (r10) (clobbers rdx)
const G_BIN: usize = 14; // + BinK index: jd_rt_op_*
const G_SLOW: usize = G_BIN + 13; // stub: bl_op(cx = r12, op = r15 + esi)
const G_COLD: usize = G_SLOW + 1; // stub: bl_op_cold(cx = r12, op = r15 + esi)
const G_EXIT: usize = G_COLD + 1; // stub: bbv_exit::bl_side_exit(cx = r12, pc = rsi)
const G_N: usize = G_EXIT + 1;
/// `[r14 + gd(i)]` = slot i.
fn gd(i: usize) -> i32 {
    (i as i32 - 16) * 8
}
/// cc2 - cc within a SendOp.
const CC2_DELTA: i32 = std::mem::offset_of!(SendOp, cc2) as i32 - std::mem::offset_of!(SendOp, cc) as i32;

struct Glob {
    tab: Box<[u64; G_N]>,
}
static GLOB: OnceLock<Glob> = OnceLock::new();

fn bin_fn(k: BinK) -> unsafe extern "C" fn(*mut ThreadHead, Value, Value) -> Value {
    match k {
        BinK::Add => rt::jd_rt_op_add,
        BinK::Sub => rt::jd_rt_op_sub,
        BinK::Mul => rt::jd_rt_op_mul,
        BinK::Div => rt::jd_rt_op_div,
        BinK::Mod => rt::jd_rt_op_mod,
        BinK::Lt => rt::jd_rt_op_lt,
        BinK::Le => rt::jd_rt_op_le,
        BinK::Gt => rt::jd_rt_op_gt,
        BinK::Ge => rt::jd_rt_op_ge,
        BinK::Eq => rt::jd_rt_op_eq,
        BinK::Ne => rt::jd_rt_op_neq,
        BinK::Aref => rt::jd_rt_op_aref,
        BinK::Lshift => rt::jd_rt_op_lshift,
    }
}
fn bin_idx(k: BinK) -> usize {
    [BinK::Add, BinK::Sub, BinK::Mul, BinK::Div, BinK::Mod, BinK::Lt, BinK::Le, BinK::Gt, BinK::Ge, BinK::Eq, BinK::Ne, BinK::Aref, BinK::Lshift]
        .iter()
        .position(|&x| x == k)
        .unwrap()
}

/// cpx5 `JDRUBY_BL_YIELD=0`: baseline `yield` always calls `jd_rt_yield`.
/// Also off in stack-proc CHECK mode (the runtime path verifies stamps).
fn bl_yield_on() -> bool {
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| {
        std::env::var("JDRUBY_BL_YIELD").map_or(true, |v| v != "0") && std::env::var("JDRUBY_STACK_PROC_CHECK").map_or(true, |v| v != "1")
    })
}
/// cpx5 baseline direct yield (as tier 2's `yield_direct`, emit.rs): a plain
/// `yield` whose home block is a compiled Proc calls the block body itself,
/// `code(th, proc.self, argc, argv, nil, proc)`, without jd_rt_yield ->
/// yield_frame -> call_proc_kw -> call_proc_full. UNDEF goes through
/// `jd_rt_yield_ret`; anything else takes `jd_rt_yield`.
unsafe extern "C" fn bl_yield(th: *mut ThreadHead, fr: *mut Frame, argc: usize, argv: *const Value, flags: u64) -> Value {
    if flags & (CALL_SPLAT | CALL_KWARGS | CALL_BLOCK_PASS) == 0 {
        let blk = rt::frame_block(fr);
        if blk.is_heap() {
            let p = blk.0 as *const u8;
            let fl = *(p as *const u64);
            let native = *(p.add(PROC_NATIVE_OFFSET) as *const u64);
            let code = *(p.add(PROC_CODE_OFFSET) as *const u64);
            let probe = 0u8;
            let sp = &probe as *const u8 as usize;
            let lim = *((th as *const u8).add(THREAD_STACK_LIMIT_OFFSET) as *const usize);
            if fl & KIND_MASK == Kind::Proc as u64 && native == 0 && code != 0 && sp >= lim {
                *((th as *mut u8).add(THREAD_KW_OFFSET)) = 0;
                let ps = *(p.add(PROC_SELF_OFFSET) as *const Value);
                let f: JdFn = std::mem::transmute(code as usize);
                let r = f(th, ps, argc, argv, NIL, blk);
                return if r.is_undef() { rt::jd_rt_yield_ret(th, blk) } else { r };
            }
        }
    }
    rt::jd_rt_yield(th, fr, argc, argv, flags)
}
/// The table (and the shared stubs), built on the first compile; None when
/// code memory is unavailable.
fn glob() -> Option<&'static Glob> {
    let g = GLOB.get_or_init(|| {
        let core_p = rt::jd_rt_core_classes(std::ptr::null_mut()) as u64;
        let mut t = Box::new([0u64; G_N]);
        t[G_REDEF] = *REDEF.get_or_init(|| unsafe { rt::jd_rt_redef_flags(std::ptr::null_mut()) as usize }) as u64;
        t[G_TRACE] = &rt::TRACE_MASK as *const _ as u64;
        t[G_SERIAL] = *SERIAL.get_or_init(|| unsafe { rt::jd_rt_method_serial(std::ptr::null_mut()) as usize }) as u64;
        t[G_CSERIAL] = unsafe { &rt::vm().const_serial as *const u64 } as u64;
        t[G_CORE] = core_p;
        t[G_BLOP] = bl_op as usize as u64;
        t[G_TRAMP] = tramp as usize as u64;
        t[G_WB] = rt::jd_rt_write_barrier as usize as u64;
        t[G_WBS] = rt::jd_rt_write_barrier_slot as usize as u64;
        t[G_YIELD] = if bl_yield_on() { bl_yield as usize as u64 } else { rt::jd_rt_yield as usize as u64 };
        t[G_FLOATNEW] = rt::jd_rt_float_new as usize as u64;
        t[G_BLBACK] = bl_back as usize as u64;
        for k in [BinK::Add, BinK::Sub, BinK::Mul, BinK::Div, BinK::Mod, BinK::Lt, BinK::Le, BinK::Gt, BinK::Ge, BinK::Eq, BinK::Ne, BinK::Aref, BinK::Lshift] {
            t[G_BIN + bin_idx(k)] = bin_fn(k) as usize as u64;
        }
        // class of an immediate (or 0) in rsi -> rax (emit.rs jd_class_of)
        let mut a = Asm::new();
        let idx = a.label();
        a.mov_ri(RDX, 0);
        a.test_ri(RSI, FIXNUM_FLAG as i32);
        a.jcc(Cc::NE, idx);
        a.mov_ri(RDX, 1);
        a.mov_rr(RAX, RSI);
        a.and_ri(RAX, FLONUM_MASK as i32);
        a.cmp_ri(RAX, FLONUM_FLAG as i32);
        a.jcc(Cc::E, idx);
        a.mov_ri(RDX, 5);
        a.mov_rr(RAX, RSI);
        a.and_ri(RAX, 0xff);
        a.cmp_ri(RAX, 12);
        a.jcc(Cc::E, idx);
        a.mov_ri(RDX, 2);
        a.cmp_ri(RSI, NIL_BITS as i32);
        a.jcc(Cc::E, idx);
        a.mov_ri(RDX, 3);
        a.cmp_ri(RSI, TRUE_BITS as i32);
        a.jcc(Cc::E, idx);
        a.mov_ri(RDX, 4);
        a.bind(idx);
        a.shl_ri(RDX, 3);
        a.mov_ri(RAX, core_p);
        a.add_rr(RAX, RDX);
        a.load(RAX, RAX, 0);
        a.ret();
        let cls = jdruby_baseline::install(&a.finish()).unwrap_or(0);
        // two-way call cache miss: the entry of cc moves to cc2 (r10 = cc2)
        let mut a = Asm::new();
        for w in 0..4 {
            a.load(RDX, R10, 8 * w - CC2_DELTA);
            a.store(R10, 8 * w, RDX);
        }
        a.ret();
        let sh = jdruby_baseline::install(&a.finish()).unwrap_or(0);
        t[G_CLSIMM] = cls as u64;
        t[G_CCSHIFT] = sh as u64;
        // slow path: rsi = op offset in the function's ops (r15); tail call
        let mut a = Asm::new();
        a.mov_rr(RDI, CX);
        a.add_rr(RSI, OPS);
        a.mov_ri(RAX, bl_op as usize as u64);
        a.jmp_r(RAX);
        t[G_SLOW] = jdruby_baseline::install(&a.finish()).unwrap_or(0) as u64;
        let mut a = Asm::new();
        a.mov_rr(RDI, CX);
        a.add_rr(RSI, OPS);
        a.mov_ri(RAX, bl_op_cold as usize as u64);
        a.jmp_r(RAX);
        t[G_COLD] = jdruby_baseline::install(&a.finish()).unwrap_or(0) as u64;
        let mut a = Asm::new();
        a.mov_rr(RDI, CX);
        a.mov_ri(RAX, bbv_exit::bl_side_exit as usize as u64);
        a.jmp_r(RAX);
        t[G_EXIT] = jdruby_baseline::install(&a.finish()).unwrap_or(0) as u64;
        for (i, n) in [(G_CLSIMM, "bl:stub_clsimm"), (G_CCSHIFT, "bl:stub_ccshift"), (G_SLOW, "bl:stub_slow"), (G_COLD, "bl:stub_cold"), (G_EXIT, "bl:stub_exit")] {
            jdruby_baseline::perf_map(t[i] as usize, 16, n);
        }
        Glob { tab: t }
    });
    (g.tab[G_CLSIMM] != 0 && g.tab[G_CCSHIFT] != 0 && g.tab[G_SLOW] != 0 && g.tab[G_COLD] != 0 && g.tab[G_EXIT] != 0).then_some(g)
}

/// Inline Array layout (same as jdruby-codegen emit.rs `ary_new_inline`).
const ARY_INLINE_MAX: usize = 16;
use jdruby_abi::{ARY_CAP_OFFSET, ARY_INLINE_OFFSET, ARY_LEN_OFFSET, ARY_PTR_OFFSET};

/// `JDRUBY_NOINLALLOC=1`: literals through the runtime (as in emit.rs).
fn inline_alloc() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var_os("JDRUBY_NOINLALLOC").is_none())
}

/// A send the generated code performs itself (no splat / kwargs / `&blk`,
/// no literal block, at most 8 arguments).
fn inline_send(s: &SendOp) -> bool {
    s.flags & (CALL_SPLAT | CALL_KWARGS | CALL_BLOCK_PASS) == 0 && s.args.len() <= 8 && !matches!(s.blk, Blk::Lit(_))
}

/// Functions that get a fast entry: methods `exec` would run with nothing
/// but a frame, a register array and positional arguments.
fn fast_entry_ok(f: &IFunc, code: &Code) -> bool {
    let pf = &f.module().prog.funcs[f.fi as usize];
    pf.kind == FuncKind::Method && pf.params.is_simple() && pf.env_slots.is_empty() && !pf.catches_return && code.nslots <= 64
}

fn translate(f: &'static IFunc, code: &Code, warm: bool) -> Option<(Vec<u8>, Option<usize>)> {
    let ops = &code.ops;
    if ops.iter().any(|o| matches!(o, Op::FrameSet(_) | Op::FramePush(..))) {
        return None;
    }
    if (code.nslots as u64) * 8 > i32::MAX as u64 / 2 || (ops.len() * std::mem::size_of::<Op>()) as u64 > i32::MAX as u64 / 2 {
        return None;
    }
    // outgoing argument area of inline sends, at [rsp]
    let maxargs = ops
        .iter()
        .map(|o| match o {
            Op::Send(s) if inline_send(s) => s.args.len(),
            Op::Yield(_, y) if y.args.len() <= 8 => y.args.len(),
            _ => 0,
        })
        .max()
        .unwrap_or(0);
    let out = ((maxargs * 8 + 15) & !15) as i32;
    let glob = glob()?;
    let o_bl = std::mem::offset_of!(IFunc, blx) as i32;
    let mut a = Asm::new();
    let body = a.label();
    a.bind(body);
    let labels: Vec<Label> = (0..ops.len()).map(|_| a.label()).collect();
    let exit = a.label(); // return rax
    let exit_undef = a.label();
    let trace_p = glob.tab[G_TRACE];
    let o_regs = std::mem::offset_of!(Cx, regs) as i32;
    let o_th = std::mem::offset_of!(Cx, th) as i32;
    let o_self = std::mem::offset_of!(Cx, self_) as i32;
    let o_fr = std::mem::offset_of!(Cx, fr) as i32;
    let o_line = std::mem::offset_of!(Frame, line) as i32;
    let o_int = std::mem::offset_of!(ThreadHead, interrupt) as i32;

    // prologue: 5 pushes keep the stack 16-byte aligned at calls
    a.push(RBX);
    a.push(R12);
    a.push(R13);
    a.push(R14);
    a.push(R15);
    if out > 0 {
        a.sub_ri(RSP, out);
    }
    a.mov_rr(CX, RDI);
    a.load(REGS, CX, o_regs);
    a.load(TH, CX, o_th);
    a.mov_ri(G, glob.tab.as_ptr() as u64 + 128);
    a.mov_ri(OPS, ops.as_ptr() as u64);
    // loop-header entries (pc0 != 0)
    let mut heads: Vec<usize> = vec![];
    for (pc, op) in ops.iter().enumerate() {
        let ts: Vec<u32> = match op {
            Op::Jump(t) => vec![*t],
            Op::Br(_, t, e) => vec![*t, *e],
            _ => vec![],
        };
        heads.extend(ts.iter().map(|&t| t as usize).filter(|&t| t <= pc && t != 0));
    }
    heads.sort_unstable();
    heads.dedup();
    for &t in &heads {
        a.cmp_ri(RSI, t as i32);
        a.jcc(Cc::E, labels[t]);
    }

    // Out-of-line slow paths: (label, pc) -> `bl_op(cx, op)`, then continue
    // at pc + 1 or take the exception path.
    let mut slow: Vec<(Label, usize)> = vec![];
    // Float paths of Bin ops: (label, slow-path label, pc); rax/rcx = operands
    let mut floats: Vec<(Label, Label, usize)> = vec![];
    // backward edges: (label, pc of the branch, target pc)
    let mut backs: Vec<(Label, usize)> = vec![];
    let exc_target = |pc: usize| -> Label {
        match code.hand_at(pc) {
            NOH => exit_undef,
            h => labels[h as usize],
        }
    };
    macro_rules! call_op {
        ($pc:expr) => {{
            let pc = $pc;
            a.mov_ri(RSI, (pc * std::mem::size_of::<Op>()) as u64);
            a.call_m(G, gd(G_SLOW));
            a.test_rr(RAX, RAX);
            a.jcc(Cc::E, exc_target(pc));
        }};
    }
    let mut br_to = |a: &mut Asm, backs: &mut Vec<(Label, usize)>, pc: usize, t: usize| -> Label {
        if t <= pc {
            let l = a.label();
            backs.push((l, t));
            l
        } else {
            labels[t]
        }
    };

    let sz = size_on();
    if sz {
        size_note("(prologue)", a.len());
    }
    // yj1 BBV: join points, type context, side-exit stubs (label, pc)
    let bbv = bbv_exit::on();
    if bbv {
        bbv_exit::stats_on();
    }
    let mut joins = vec![false; ops.len() + 1];
    if bbv {
        joins[0] = true;
        for (pc, op) in ops.iter().enumerate() {
            match op {
                Op::Jump(t) => joins[*t as usize] = true,
                Op::Br(_, t, e) | Op::BrUndef(_, t, e) => {
                    joins[*t as usize] = true;
                    joins[*e as usize] = true;
                }
                _ => {}
            }
            if code.hand_at(pc) != NOH {
                joins[code.hand_at(pc) as usize] = true;
            }
        }
    }
    let mut ctx = Ctx { fix: vec![false; code.nslots as usize], arith: false, cmp: false };
    let mut exits: Vec<(Label, usize)> = vec![];
    let mut ivmiss: Vec<(Label, usize, u64)> = vec![];
    for (pc, op) in ops.iter().enumerate() {
        a.bind(labels[pc]);
        let s0 = a.len();
        // BBV: the op at pc runs specialised (guards side-exit) unless the
        // exit profile made this site generic
        let spec = bbv && !bbv_exit::generic(f, pc);
        if bbv && joins[pc] {
            ctx.clear();
        }
        if bbv {
            match op {
                Op::Imm(d, v) => ctx.set(*d, v.0 & FIXNUM_FLAG != 0),
                Op::Mov(d, s) => {
                    let k = ctx.fix(*s);
                    ctx.set(*d, k);
                }
                // no Ruby code runs (a REDEF test stays valid); d is redefined
                Op::IsNil(d, _) | Op::IsType(d, _, _) | Op::Str(d, ..) | Op::FStr(d, ..) | Op::IvarGet(d, ..) | Op::SelfV(d) => ctx.set(*d, false),
                Op::Line(..) | Op::Position(..) | Op::Poll if spec => {}
                Op::Bin(..) | Op::Jump(..) | Op::Br(..) | Op::BrUndef(..) | Op::Ret(..) => {}
                _ => ctx.clear(),
            }
        }
        let handled = match op {
            // BBV fixnum Bin: guards only for operands not proved yet, the
            // REDEF test once per region, failure/overflow = side exit
            Op::Bin(k, d, x, y)
                if spec && matches!(k, BinK::Add | BinK::Sub | BinK::Mul | BinK::Lt | BinK::Le | BinK::Gt | BinK::Ge | BinK::Eq | BinK::Ne) =>
            {
                let l = a.label();
                exits.push((l, pc));
                bbv_exit::SIDE_EXIT_SITES.fetch_add(1, Relaxed);
                let arith = matches!(k, BinK::Add | BinK::Sub | BinK::Mul);
                a.load(RAX, REGS, rd(*x));
                a.load(RCX, REGS, rd(*y));
                let (kx, ky) = (ctx.fix(*x), ctx.fix(*y));
                match (kx, ky) {
                    (true, true) => {
                        bbv_exit::GUARDS_ELIDED.fetch_add(1, Relaxed);
                    }
                    (true, false) | (false, true) => {
                        a.test_ri(if kx { RCX } else { RAX }, FIXNUM_FLAG as i32);
                        a.jcc(Cc::E, l);
                        bbv_exit::GUARDS_ELIDED.fetch_add(1, Relaxed);
                        bbv_exit::GUARDS_EMITTED.fetch_add(1, Relaxed);
                    }
                    (false, false) => {
                        a.mov_rr(RDX, RAX);
                        a.and_rr(RDX, RCX);
                        a.test_ri(RDX, FIXNUM_FLAG as i32);
                        a.jcc(Cc::E, l);
                        bbv_exit::GUARDS_EMITTED.fetch_add(1, Relaxed);
                    }
                }
                let have = if arith { ctx.arith } else { ctx.cmp };
                if have {
                    bbv_exit::REDEF_ELIDED.fetch_add(1, Relaxed);
                } else {
                    a.load(RDX, G, gd(G_REDEF));
                    a.test32_mi(RDX, 0, if arith { REDEF_INT_ARITH } else { REDEF_INT_CMP });
                    a.jcc(Cc::NE, l);
                    if arith {
                        ctx.arith = true;
                    } else {
                        ctx.cmp = true;
                    }
                }
                match k {
                    BinK::Add => {
                        a.sub_ri(RAX, 1);
                        a.add_rr(RAX, RCX);
                        a.jcc(Cc::O, l);
                        a.store(REGS, rd(*d), RAX);
                    }
                    BinK::Sub => {
                        a.sub_rr(RAX, RCX);
                        a.jcc(Cc::O, l);
                        a.add_ri(RAX, 1);
                        a.store(REGS, rd(*d), RAX);
                    }
                    BinK::Mul => {
                        a.sub_ri(RAX, 1);
                        a.sar_ri(RCX, 1);
                        a.imul_rr(RAX, RCX);
                        a.jcc(Cc::O, l);
                        a.add_ri(RAX, 1);
                        a.store(REGS, rd(*d), RAX);
                    }
                    _ => {
                        let cc = match k {
                            BinK::Lt => Cc::L,
                            BinK::Le => Cc::LE,
                            BinK::Gt => Cc::G,
                            BinK::Ge => Cc::GE,
                            BinK::Eq => Cc::E,
                            _ => Cc::NE,
                        };
                        a.mov_ri(RDX, FALSE_BITS);
                        a.mov_ri(R8, TRUE_BITS);
                        a.cmp_rr(RAX, RCX);
                        a.cmov(cc, RDX, R8);
                        a.store(REGS, rd(*d), RDX);
                    }
                }
                ctx.set(*x, true);
                ctx.set(*y, true);
                ctx.set(*d, arith);
                true
            }
            Op::Bin(..) if bbv => {
                // generic Bin: may run Ruby code / rejoin with any type
                ctx.clear();
                false
            }
            // BBV IvarGet: guard chain over the site's SlotCache plus
            // IV_WAYS older (class, index) pairs, like YJIT's
            // `jit_chain_guard` on getinstancevariable (codegen.rs
            // GET_IVAR_MAX_DEPTH); a miss runs the op and shifts the
            // previous entry into the chain (`bl_ivar_miss`)
            Op::IvarGet(d, ns) if spec => {
                let sc = &ns.sc;
                let l = a.label();
                let ways: &'static mut [u64; 2 * IV_WAYS] = Box::leak(Box::new([0u64; 2 * IV_WAYS]));
                let wp = ways.as_ptr() as u64;
                ivmiss.push((l, pc, wp));
                let hit = a.label();
                a.load(RAX, CX, o_self);
                a.test_ri(RAX, IMMEDIATE_MASK as i32);
                a.jcc(Cc::NE, l);
                a.test_rr(RAX, RAX);
                a.jcc(Cc::E, l);
                a.load(RDX, RAX, 8);
                a.mov_ri(R10, sc.get() as u64);
                a.cmp_rm(RDX, R10, 0);
                a.jcc(Cc::E, hit);
                a.mov_ri(R10, wp);
                for w in 0..IV_WAYS {
                    if w > 0 {
                        a.add_ri(R10, 16);
                    }
                    a.cmp_rm(RDX, R10, 0);
                    a.jcc(Cc::E, hit);
                }
                a.jmp(l);
                a.bind(hit);
                a.load(RCX, R10, 8);
                a.sub_ri(RCX, 1);
                a.load(RDX, RAX, 0);
                a.shr_ri(RDX, 32);
                a.cmp_rr(RCX, RDX);
                a.jcc(Cc::AE, l);
                a.shl_ri(RCX, 3);
                a.add_rr(RCX, RAX);
                a.load(RDX, RCX, OBJ_SLOTS_OFFSET as i32);
                a.mov_ri(R8, NIL_BITS);
                a.cmp_ri(RDX, UNDEF_BITS as i32);
                a.cmov(Cc::E, RDX, R8);
                a.store(REGS, rd(*d), RDX);
                true
            }
            // BBV: string literal = direct runtime call (perf1: Str* 2.7M
            // bl_op dispatches per Rails run); YJIT putstring/putchilledstring
            Op::Str(d, l) if spec => {
                let (p, n, fl) = (&l.p, &l.n, &l.fl);
                a.mov_rr(RDI, TH);
                a.mov_ri(RSI, *p as u64);
                a.mov_ri(RDX, *n as u64);
                a.mov_ri(RCX, *fl);
                a.mov_ri(RAX, rt::jd_rt_str_new as usize as u64);
                a.call_r(RAX);
                a.store(REGS, rd(*d), RAX);
                true
            }
            Op::Position(n) if spec => {
                a.load(RAX, CX, o_fr);
                a.store32_i(RAX, o_line, *n);
                true
            }
            Op::Line(n) if spec => {
                let l = a.label();
                exits.push((l, pc));
                a.load(RAX, CX, o_fr);
                a.store32_i(RAX, o_line, *n);
                a.load(RAX, G, gd(G_TRACE));
                a.test32_mi(RAX, 0, rt::trace_ev::LINE);
                a.jcc(Cc::NE, l);
                true
            }
            Op::Poll if spec => {
                let l = a.label();
                exits.push((l, pc));
                a.cmp_mi(TH, o_int, 0);
                a.jcc(Cc::NE, l);
                true
            }
            _ => false,
        };
        if handled {
            if sz {
                size_note(op_name(op), a.len() - s0);
            }
            continue;
        }
        match op {
            Op::Imm(d, v) => {
                if (v.0 as i64) >= i32::MIN as i64 && (v.0 as i64) <= i32::MAX as i64 {
                    a.store_i32(REGS, rd(*d), v.0 as i64 as i32);
                } else {
                    a.mov_ri(RAX, v.0);
                    a.store(REGS, rd(*d), RAX);
                }
            }
            Op::SelfV(d) => {
                a.load(RAX, CX, o_self);
                a.store(REGS, rd(*d), RAX);
            }
            Op::Mov(d, s) => {
                a.load(RAX, REGS, rd(*s));
                a.store(REGS, rd(*d), RAX);
            }
            Op::IsNil(d, s) => {
                a.mov_ri(RDX, FALSE_BITS);
                a.mov_ri(R8, TRUE_BITS);
                a.cmp_mi(REGS, rd(*s), NIL_BITS as i32);
                a.cmov(Cc::E, RDX, R8);
                a.store(REGS, rd(*d), RDX);
            }
            // `#:` entry check inline (cg21): tag test, then the heap kind
            // byte (Header.flags bits 0..8); same answers as `is_type`
            Op::IsType(d, s, t) if *t != jdruby_ir::DeclTy::Untyped as u8 => {
                use jdruby_ir::DeclTy as D;
                let done = a.label();
                a.load(RAX, REGS, rd(*s));
                a.mov_ri(RDX, TRUE_BITS);
                if *t == D::Nil as u8 {
                    a.mov_ri(R8, FALSE_BITS);
                    a.cmp_ri(RAX, NIL_BITS as i32);
                    a.cmov(Cc::NE, RDX, R8);
                } else {
                    let kind = if *t == D::Integer as u8 {
                        a.test_ri(RAX, FIXNUM_FLAG as i32);
                        a.jcc(Cc::NE, done);
                        Kind::Bignum
                    } else if *t == D::Float as u8 {
                        a.mov_rr(RCX, RAX);
                        a.and_ri(RCX, FLONUM_MASK as i32);
                        a.cmp_ri(RCX, FLONUM_FLAG as i32);
                        a.jcc(Cc::E, done);
                        Kind::Float
                    } else if *t == D::String as u8 {
                        Kind::String
                    } else {
                        Kind::Array
                    };
                    a.mov_ri(RDX, FALSE_BITS);
                    a.test_ri(RAX, IMMEDIATE_MASK as i32);
                    a.jcc(Cc::NE, done);
                    a.test_rr(RAX, RAX);
                    a.jcc(Cc::E, done);
                    a.mov_ri(R8, TRUE_BITS);
                    a.cmp8_mi(RAX, 0, kind as u8);
                    a.cmov(Cc::E, RDX, R8);
                }
                a.bind(done);
                a.store(REGS, rd(*d), RDX);
            }
            Op::FStr(d, l) => {
                let c = &l.c;
                // frozen literal: the pinned fstring once resolved (embedded
                // if already known, else loaded from the op's cell; empty
                // cell -> `bl_op` fills it)
                let v = unsafe { *c.get() };
                if !v.is_undef() {
                    a.mov_ri(RAX, v.0);
                    a.store(REGS, rd(*d), RAX);
                } else {
                    let l = a.label();
                    slow.push((l, pc));
                    a.mov_ri(RAX, c.get() as u64);
                    a.load(RAX, RAX, 0);
                    a.cmp_ri(RAX, UNDEF_BITS as i32);
                    a.jcc(Cc::E, l);
                    a.store(REGS, rd(*d), RAX);
                }
            }
            Op::Not(d, s) => {
                let l = a.label();
                slow.push((l, pc));
                a.load(RAX, G, gd(G_REDEF));
                a.test32_mi(RAX, 0, REDEF_NOT);
                a.jcc(Cc::NE, l);
                a.load(RAX, REGS, rd(*s));
                a.mov_ri(RDX, TRUE_BITS);
                a.mov_ri(R8, FALSE_BITS);
                a.test_ri(RAX, !(NIL_BITS as i32));
                a.cmov(Cc::NE, RDX, R8);
                a.store(REGS, rd(*d), RDX);
            }
            Op::Position(n) => {
                a.load(RAX, CX, o_fr);
                a.store32_i(RAX, o_line, *n);
            }
            Op::Line(n) => {
                let l = a.label();
                slow.push((l, pc));
                a.load(RAX, CX, o_fr);
                a.store32_i(RAX, o_line, *n);
                a.load(RAX, G, gd(G_TRACE));
                a.test32_mi(RAX, 0, rt::trace_ev::LINE);
                a.jcc(Cc::NE, l);
            }
            Op::Poll => {
                let l = a.label();
                slow.push((l, pc));
                a.cmp_mi(TH, o_int, 0);
                a.jcc(Cc::NE, l);
            }
            Op::Bin(k, d, x, y)
                if matches!(k, BinK::Add | BinK::Sub | BinK::Mul | BinK::Lt | BinK::Le | BinK::Gt | BinK::Ge | BinK::Eq | BinK::Ne) =>
            {
                let l = a.label();
                slow.push((l, pc));
                let arith = matches!(k, BinK::Add | BinK::Sub | BinK::Mul);
                let fl = if matches!(k, BinK::Eq | BinK::Ne) { l } else { a.label() };
                a.load(RAX, REGS, rd(*x));
                a.load(RCX, REGS, rd(*y));
                a.mov_rr(RDX, RAX);
                a.and_rr(RDX, RCX);
                a.test_ri(RDX, FIXNUM_FLAG as i32);
                a.jcc(Cc::E, fl);
                if fl != l {
                    floats.push((fl, l, pc));
                }
                a.load(RDX, G, gd(G_REDEF));
                a.test32_mi(RDX, 0, if arith { REDEF_INT_ARITH } else { REDEF_INT_CMP });
                a.jcc(Cc::NE, l);
                match k {
                    BinK::Add => {
                        a.sub_ri(RAX, 1);
                        a.add_rr(RAX, RCX);
                        a.jcc(Cc::O, l);
                        a.store(REGS, rd(*d), RAX);
                    }
                    BinK::Sub => {
                        a.sub_rr(RAX, RCX);
                        a.jcc(Cc::O, l);
                        a.add_ri(RAX, 1);
                        a.store(REGS, rd(*d), RAX);
                    }
                    BinK::Mul => {
                        a.sub_ri(RAX, 1);
                        a.sar_ri(RCX, 1);
                        a.imul_rr(RAX, RCX);
                        a.jcc(Cc::O, l);
                        a.add_ri(RAX, 1);
                        a.store(REGS, rd(*d), RAX);
                    }
                    _ => {
                        let cc = match k {
                            BinK::Lt => Cc::L,
                            BinK::Le => Cc::LE,
                            BinK::Gt => Cc::G,
                            BinK::Ge => Cc::GE,
                            BinK::Eq => Cc::E,
                            _ => Cc::NE,
                        };
                        a.mov_ri(RDX, FALSE_BITS);
                        a.mov_ri(R8, TRUE_BITS);
                        a.cmp_rr(RAX, RCX);
                        a.cmov(cc, RDX, R8);
                        a.store(REGS, rd(*d), RDX);
                    }
                }
            }
            Op::Jump(t) => {
                let l = br_to(&mut a, &mut backs, pc, *t as usize);
                a.jmp(l);
            }
            Op::Br(c, t, e) => {
                let lt = br_to(&mut a, &mut backs, pc, *t as usize);
                let le = br_to(&mut a, &mut backs, pc, *e as usize);
                a.load(RAX, REGS, rd(*c));
                a.test_ri(RAX, !(NIL_BITS as i32));
                a.jcc(Cc::NE, lt);
                a.jmp(le);
            }
            Op::BrUndef(r, t, e) => {
                a.cmp_mi(REGS, rd(*r), UNDEF_BITS as i32);
                a.jcc(Cc::E, labels[*t as usize]);
                a.jmp(labels[*e as usize]);
            }
            Op::Ret(r) => {
                a.load(RAX, REGS, rd(*r));
                a.jmp(exit);
            }
            Op::Send(s) if inline_send(s) => {
                // `send`'s monomorphic fast path, then a direct call of the
                // cached code (a baseline callee's fast entry instead of
                // `tramp`); a miss runs the op in `bl_op` (which fills the cache)
                let ways = unsafe { [(*s.cc.get()).words, (*s.cc2.get()).words] };
                'send: {
                if warm && ways.iter().all(|w| w[0] == 0) {
                    // not run before this compile: only `bl_op_cold` (~16
                    // bytes instead of ~250; it recompiles once warm)
                    a.mov_ri(RSI, (pc * std::mem::size_of::<Op>()) as u64);
                    a.call_m(G, gd(G_COLD));
                    a.test_rr(RAX, RAX);
                    a.jcc(Cc::E, exc_target(pc));
                    break 'send;
                }
                let l = a.label();
                slow.push((l, pc));
                let cc = s.cc.get() as u64;
                a.load(RSI, REGS, rd(s.recv));
                class_of(&mut a); // rax
                // two ways: cc, then cc2 (on a miss of both, cc moves to cc2
                // through the shared stub and the slow path refills cc)
                debug_assert_eq!(s.cc2.get() as i64 - s.cc.get() as i64, CC2_DELTA as i64);
                let hit = a.label();
                a.mov_ri(R10, cc);
                a.test_rr(RAX, RAX);
                a.jcc(Cc::E, l);
                a.cmp_rm(RAX, R10, 0);
                a.jcc(Cc::E, hit);
                a.add_ri(R10, CC2_DELTA);
                a.cmp_rm(RAX, R10, 0);
                a.jcc(Cc::E, hit);
                a.call_m(G, gd(G_CCSHIFT));
                a.jmp(l);
                a.bind(hit);
                a.load(R11, G, gd(G_SERIAL));
                a.load(R11, R11, 0);
                a.cmp_rm(R11, R10, 8);
                a.jcc(Cc::NE, l);
                let generic = a.label();
                let argc = s.args.len();
                let nm = rt::sym::sym_str(s.name);
                // What the site's two ways hold now (filled by the calls
                // before this compile) decides which special paths are worth
                // their bytes: attr paths only for an attr entry, the
                // fast-entry check only for interpreted code. Another entry
                // later takes the generic call (correct, a bit slower).
                let me_kind = |w: &[u64; 4]| if w[2] == 0 { 0xff } else { unsafe { *((w[2] as usize + ME_KIND_OFFSET) as *const u8) } };
                let want_attr = !warm || ways.iter().any(|w| w[0] != 0 && me_kind(w) == if argc == 0 { 2 } else { 3 });
                let want_fast = !warm || ways.iter().any(|w| w[0] != 0 && w[3] == tramp as usize as u64);
                // Integer#& | ^ >> on fixnums (the cached entry is the builtin)
                if argc == 1 && matches!(nm, "&" | "|" | "^" | ">>") {
                    let int_l = a.label();
                    a.load(RCX, REGS, rd(s.args[0]));
                    a.mov_rr(RDX, RSI);
                    a.and_rr(RDX, RCX);
                    a.test_ri(RDX, FIXNUM_FLAG as i32);
                    a.jcc(Cc::E, int_l);
                    a.load(RDX, R10, 16);
                    a.cmp8_mi(RDX, ME_KIND_OFFSET as i32, 0);
                    a.jcc(Cc::NE, int_l);
                    a.cmp_rm(RAX, RDX, ME_OWNER_OFFSET as i32);
                    a.jcc(Cc::NE, int_l);
                    a.mov_ri(R11, s.name.0);
                    a.cmp_rm(R11, RDX, ME_ORIG_NAME_OFFSET as i32);
                    a.jcc(Cc::NE, int_l);
                    a.mov_rr(RAX, RSI);
                    match nm {
                        "&" => a.and_rr(RAX, RCX),
                        "|" => a.or_rr(RAX, RCX),
                        "^" => {
                            a.xor_rr(RAX, RCX);
                            a.mov_ri(RDX, 1);
                            a.or_rr(RAX, RDX);
                        }
                        _ => {
                            // 0 <= k <= 63 (else the builtin)
                            a.sar_ri(RCX, 1);
                            a.cmp_ri(RCX, 63);
                            a.jcc(Cc::A, int_l);
                            a.sar_ri(RAX, 1);
                            a.sar_cl(RAX);
                            a.shl_ri(RAX, 1);
                            a.mov_ri(RDX, 1);
                            a.or_rr(RAX, RDX);
                        }
                    }
                    a.store(REGS, rd(s.dst), RAX);
                    a.jmp(labels[pc + 1]);
                    a.bind(int_l);
                }
                // attr_reader / attr_writer through the entry's SlotCache
                // (attr_writer methods are named `x=`)
                if want_attr && (argc == 0 || (argc == 1 && nm.ends_with('=') && nm.len() > 1 && !nm.ends_with("=="))) && matches!(s.blk, Blk::None) {
                    a.test_ri(RSI, IMMEDIATE_MASK as i32);
                    a.jcc(Cc::NE, generic);
                    a.load(RDX, R10, 16);
                    a.cmp8_mi(RDX, ME_KIND_OFFSET as i32, if argc == 0 { 2 } else { 3 });
                    a.jcc(Cc::NE, generic);
                    a.cmp_rm(RAX, RDX, ME_IC_OFFSET as i32);
                    a.jcc(Cc::NE, generic);
                    a.load(RCX, RDX, ME_IC_OFFSET as i32 + 8);
                    a.sub_ri(RCX, 1);
                    a.load(RDX, RSI, 0);
                    if argc == 1 {
                        a.test_ri(RDX, FL_FROZEN as i32);
                        a.jcc(Cc::NE, generic);
                    }
                    a.shr_ri(RDX, 32);
                    a.cmp_rr(RCX, RDX);
                    a.jcc(Cc::AE, generic);
                    a.shl_ri(RCX, 3);
                    a.add_rr(RCX, RSI);
                    if argc == 0 {
                        a.load(RDX, RCX, OBJ_SLOTS_OFFSET as i32);
                        a.mov_ri(R8, NIL_BITS);
                        a.cmp_ri(RDX, UNDEF_BITS as i32);
                        a.cmov(Cc::E, RDX, R8);
                        a.store(REGS, rd(s.dst), RDX);
                    } else {
                        let nb = a.label();
                        a.load(RDX, REGS, rd(s.args[0]));
                        a.store(RCX, OBJ_SLOTS_OFFSET as i32, RDX);
                        a.store(REGS, rd(s.dst), RDX);
                        a.test_ri(RDX, IMMEDIATE_MASK as i32);
                        a.jcc(Cc::NE, nb);
                        a.test_rr(RDX, RDX);
                        a.jcc(Cc::E, nb);
                        a.mov_rr(RDI, RSI);
                        a.mov_rr(RSI, RDX);
                        a.call_m(G, gd(G_WB));
                        a.bind(nb);
                    }
                    a.jmp(labels[pc + 1]);
                }
                a.bind(generic);
                a.cmp_rm(RSP, TH, THREAD_STACK_LIMIT_OFFSET as i32);
                a.jcc(Cc::B, l);
                a.store8_i(TH, THREAD_KW_OFFSET as i32, 0);
                for (i, &r) in s.args.iter().enumerate() {
                    a.load(RAX, REGS, rd(r));
                    a.store(RSP, 8 * i as i32, RAX);
                }
                a.mov_rr(RDI, TH);
                a.mov_ri(RDX, s.args.len() as u64);
                if s.args.is_empty() {
                    a.mov_ri(RCX, 0);
                } else {
                    a.mov_rr(RCX, RSP);
                }
                match s.blk {
                    Blk::Pass(r) => a.load(R8, REGS, rd(r)),
                    _ => a.mov_ri(R8, NIL_BITS),
                }
                a.load(R9, R10, 16);
                a.load(RAX, R10, 24);
                // tramp + method entry of an IFunc with a fast entry -> call that
                let go = a.label();
                if want_fast {
                    a.cmp_rm(RAX, G, gd(G_TRAMP));
                    a.jcc(Cc::NE, go);
                    // data = words[2] is the method entry (call.rs `dispatch`);
                    // checked like `resolve` does: kind byte, then sub-kind dword
                    a.cmp8_mi(R9, 0, Kind::Internal as u8);
                    a.jcc(Cc::NE, go);
                    a.cmp32_mi(R9, (FL_KIND_SHIFT / 8) as i32, rt::INT_ME as i32);
                    a.jcc(Cc::NE, go);
                    a.load(R11, R9, ME_META_OFFSET as i32);
                    // cg32: a compact stub reference (low bit) is no IFunc: slow path
                    a.test_ri(R11, 1);
                    a.jcc(Cc::NE, go);
                    a.load(R11, R11, o_bl);
                    a.test_rr(R11, R11);
                    a.jcc(Cc::E, go);
                    a.mov_rr(RAX, R11);
                }
                a.bind(go);
                a.call_r(RAX);
                a.cmp_ri(RAX, UNDEF_BITS as i32);
                a.jcc(Cc::E, exc_target(pc));
                a.store(REGS, rd(s.dst), RAX);
                }
            }
            Op::EnvGet(d, hops, slot) => {
                env_at(&mut a, *hops);
                a.load(RAX, RAX, (ENV_SLOTS_OFFSET + 8 * *slot as usize) as i32);
                a.store(REGS, rd(*d), RAX);
            }
            Op::EnvSet(hops, slot, s) => {
                let done = a.label();
                env_at(&mut a, *hops);
                a.load(RSI, REGS, rd(*s));
                a.store(RAX, (ENV_SLOTS_OFFSET + 8 * *slot as usize) as i32, RSI);
                a.test_ri(RSI, IMMEDIATE_MASK as i32);
                a.jcc(Cc::NE, done);
                a.test_rr(RSI, RSI);
                a.jcc(Cc::E, done);
                a.mov_rr(RDI, RAX);
                a.call_m(G, gd(G_WB));
                a.bind(done);
            }
            Op::Aset(d, r3) => {
                let [x, i, v] = &**r3;
                // jd_rt_op_aset's Array fast path (in-bounds, not frozen)
                let l = a.label();
                slow.push((l, pc));
                let done = a.label();
                a.load(RAX, REGS, rd(*x));
                a.load(RCX, REGS, rd(*i));
                a.test_ri(RCX, FIXNUM_FLAG as i32);
                a.jcc(Cc::E, l);
                ary_guard(&mut a, l);
                a.test_ri(RDX, FL_FROZEN as i32); // rdx = flags
                a.jcc(Cc::NE, l);
                // yj11: a packed Array (runtime buf.rs ARY_PACK_FIX/FLO) takes
                // inline only a value that keeps it packed
                {
                    let ok = a.label();
                    let flo = a.label();
                    a.test_ri(RDX, jdruby_runtime::buf::ARY_PACKED as i32);
                    a.jcc(Cc::E, ok);
                    a.load(R8, REGS, rd(*v));
                    a.test_ri(RDX, jdruby_runtime::buf::ARY_PACK_FIX as i32);
                    a.jcc(Cc::E, flo);
                    a.test_ri(R8, FIXNUM_FLAG as i32);
                    a.jcc(Cc::E, l);
                    a.jmp(ok);
                    a.bind(flo);
                    a.and_ri(R8, 3);
                    a.cmp_ri(R8, 2);
                    a.jcc(Cc::NE, l);
                    a.bind(ok);
                }
                a.sar_ri(RCX, 1);
                a.load32(RDX, RAX, ARY_LEN_OFFSET as i32);
                a.cmp_rr(RCX, RDX);
                a.jcc(Cc::AE, l);
                // yj9: index < cap too (a copy-on-write Array has cap 0:
                // its stores go through the runtime, which copies first)
                a.load32(RDX, RAX, ARY_CAP_OFFSET as i32);
                a.cmp_rr(RCX, RDX);
                a.jcc(Cc::AE, l);
                a.load(RDX, RAX, ARY_PTR_OFFSET as i32);
                a.shl_ri(RCX, 3);
                a.add_rr(RCX, RDX);
                a.load(RDX, REGS, rd(*v));
                a.store(RCX, 0, RDX);
                a.store(REGS, rd(*d), RDX);
                // jd_rt_write_barrier_slot(a, slot, v)
                a.test_ri(RDX, IMMEDIATE_MASK as i32);
                a.jcc(Cc::NE, done);
                a.test_rr(RDX, RDX);
                a.jcc(Cc::E, done);
                a.mov_rr(RDI, RAX);
                a.mov_rr(RSI, RCX);
                a.call_m(G, gd(G_WBS));
                a.bind(done);
            }
            Op::ConstLex(d, ns) => {
                let sc = &ns.sc;
                let l = a.label();
                slow.push((l, pc));
                a.mov_ri(R10, sc.get() as u64);
                a.load(RAX, G, gd(G_CSERIAL));
                a.load(RAX, RAX, 0);
                a.cmp_rm(RAX, R10, 0);
                a.jcc(Cc::NE, l);
                a.load(RAX, R10, 8);
                a.test_rr(RAX, RAX);
                a.jcc(Cc::E, l);
                a.store(REGS, rd(*d), RAX);
            }
            // yj2 ic_const.rs: serial (+ base) compare, value load
            Op::ConstTop(d, ns) => {
                let sc = &ns.sc;
                let l = a.label();
                slow.push((l, pc));
                a.mov_ri(R10, sc.get() as u64);
                a.load(RAX, G, gd(G_CSERIAL));
                a.load(RAX, RAX, 0);
                a.cmp_rm(RAX, R10, 0);
                a.jcc(Cc::NE, l);
                a.load(RAX, R10, 8);
                a.store(REGS, rd(*d), RAX);
            }
            Op::ConstScoped(d, ss) => {
                let (b, c) = (&ss.b, &ss.c);
                let l = a.label();
                slow.push((l, pc));
                a.mov_ri(R10, c.get() as u64);
                a.load(RAX, G, gd(G_CSERIAL));
                a.load(RAX, RAX, 0);
                a.cmp_rm(RAX, R10, 0);
                a.jcc(Cc::NE, l);
                a.load(RAX, REGS, rd(*b));
                a.cmp_rm(RAX, R10, 8);
                a.jcc(Cc::NE, l);
                a.load(RAX, R10, 16);
                a.store(REGS, rd(*d), RAX);
            }
            Op::Arr(d, elems) if (1..=ARY_INLINE_MAX).contains(&elems.len()) && inline_alloc() => {
                // emit.rs `ary_new_inline`: TLAB bump of an Array with the
                // elements inline (no barrier: fresh young object)
                let l = a.label();
                slow.push((l, pc));
                let n = elems.len();
                let size = (ARY_INLINE_OFFSET + 8 * n) as i32;
                a.load(R10, TH, THREAD_TLAB_OFFSET as i32);
                a.test_rr(R10, R10);
                a.jcc(Cc::E, l);
                a.load(RAX, R10, TLAB_CURSOR_OFFSET as i32);
                a.lea(RDX, RAX, size);
                a.cmp_rm(RDX, R10, TLAB_LIMIT_OFFSET as i32);
                a.jcc(Cc::A, l);
                a.store(R10, TLAB_CURSOR_OFFSET as i32, RDX);
                a.add_mi(R10, TLAB_COUNT_OFFSET as i32, 1);
                // start bit: block + START_BM + 8 * (g >> 6), bit g & 63
                a.mov_rr(R11, RAX);
                a.and_ri(R11, -(GC_BLOCK_SIZE as i32));
                a.mov_rr(RDX, RAX);
                a.sub_rr(RDX, R11);
                a.shr_ri(RDX, 3);
                a.mov_rr(RCX, RDX);
                a.shr_ri(RDX, 6);
                a.shl_ri(RDX, 3);
                a.add_rr(R11, RDX);
                a.mov_ri(R8, 1);
                a.shl_cl(R8); // cl & 63 = g & 63
                a.or_mr(R11, GC_OFF_START_BM as i32, R8);
                a.store_i32(RAX, 0, Kind::Array as i32);
                a.load(RCX, G, gd(G_CORE));
                a.load(RCX, RCX, 8 * CC_ARRAY as i32);
                a.store(RAX, 8, RCX);
                a.lea(RCX, RAX, ARY_INLINE_OFFSET as i32);
                a.store(RAX, ARY_PTR_OFFSET as i32, RCX);
                a.store32_i(RAX, ARY_LEN_OFFSET as i32, n as u32);
                a.store32_i(RAX, ARY_CAP_OFFSET as i32, n as u32);
                for (i, &r) in elems.iter().enumerate() {
                    a.load(RCX, REGS, rd(r));
                    a.store(RAX, ARY_INLINE_OFFSET as i32 + 8 * i as i32, RCX);
                }
                a.store(REGS, rd(*d), RAX);
            }
            Op::Bin(k @ (BinK::Div | BinK::Mod), d, x, y) => {
                // `binop`'s floor division / modulo of fixnums (y != 0)
                let l = a.label();
                slow.push((l, pc));
                let fl = if *k == BinK::Div { a.label() } else { l };
                if fl != l {
                    floats.push((fl, l, pc));
                }
                a.load(RAX, REGS, rd(*x));
                a.load(RCX, REGS, rd(*y));
                a.mov_rr(RDX, RAX);
                a.and_rr(RDX, RCX);
                a.test_ri(RDX, FIXNUM_FLAG as i32);
                a.jcc(Cc::E, fl);
                a.load(RDX, G, gd(G_REDEF));
                a.test32_mi(RDX, 0, REDEF_INT_ARITH);
                a.jcc(Cc::NE, l);
                a.sar_ri(RAX, 1);
                a.sar_ri(RCX, 1);
                a.test_rr(RCX, RCX);
                a.jcc(Cc::E, l);
                a.cqo();
                a.idiv_r(RCX);
                let ok = a.label();
                // rax = q, rdx = r; adjust when r != 0 and sign(r) != sign(y)
                a.test_rr(RDX, RDX);
                a.jcc(Cc::E, ok);
                a.mov_rr(R8, RDX);
                a.xor_rr(R8, RCX);
                a.jcc(Cc::NS, ok);
                if *k == BinK::Div {
                    a.sub_ri(RAX, 1);
                } else {
                    a.add_rr(RDX, RCX);
                }
                a.bind(ok);
                if *k == BinK::Mod {
                    a.mov_rr(RAX, RDX);
                }
                // retag (q can leave the fixnum range only for MIN / -1)
                a.add_rr(RAX, RAX);
                a.jcc(Cc::O, l);
                a.add_ri(RAX, 1);
                a.store(REGS, rd(*d), RAX);
            }
            Op::Bin(BinK::Aref, d, x, y) => {
                // jd_rt_op_aref's Array fast path
                let l = a.label();
                slow.push((l, pc));
                let nil = a.label();
                let done = a.label();
                a.load(RAX, REGS, rd(*x));
                a.load(RCX, REGS, rd(*y));
                a.test_ri(RCX, FIXNUM_FLAG as i32);
                a.jcc(Cc::E, l);
                ary_guard(&mut a, l);
                a.sar_ri(RCX, 1);
                a.load32(RDX, RAX, ARY_LEN_OFFSET as i32);
                let pos = a.label();
                a.test_rr(RCX, RCX);
                a.jcc(Cc::NS, pos);
                a.add_rr(RCX, RDX);
                a.bind(pos);
                a.cmp_rr(RCX, RDX);
                a.jcc(Cc::AE, nil);
                a.load(RDX, RAX, ARY_PTR_OFFSET as i32);
                a.shl_ri(RCX, 3);
                a.add_rr(RCX, RDX);
                a.load(RAX, RCX, 0);
                a.store(REGS, rd(*d), RAX);
                a.jmp(done);
                a.bind(nil);
                a.store_i32(REGS, rd(*d), NIL_BITS as i32);
                a.bind(done);
            }
            Op::IvarGet(d, ns) => {
                let sc = &ns.sc;
                let l = a.label();
                slow.push((l, pc));
                ivar_guard(&mut a, sc.get() as u64, l, o_self, false);
                // rax = self, rcx = slot address
                a.load(RDX, RCX, 0);
                a.mov_ri(R8, NIL_BITS);
                a.cmp_ri(RDX, UNDEF_BITS as i32);
                a.cmov(Cc::E, RDX, R8);
                a.store(REGS, rd(*d), RDX);
            }
            Op::IvarSet(src, ns) => {
                let sc = &ns.sc;
                let l = a.label();
                slow.push((l, pc));
                let done = a.label();
                ivar_guard(&mut a, sc.get() as u64, l, o_self, true);
                a.load(RSI, REGS, rd(*src));
                a.store(RCX, 0, RSI);
                a.test_ri(RSI, IMMEDIATE_MASK as i32);
                a.jcc(Cc::NE, done);
                a.test_rr(RSI, RSI);
                a.jcc(Cc::E, done);
                a.mov_rr(RDI, RAX);
                a.call_m(G, gd(G_WB));
                a.bind(done);
            }
            Op::Bin(k, d, x, y) => bin_call(&mut a, *k, *d, *x, *y, exc_target(pc)),
            Op::Yield(d, y) if y.args.len() <= 8 => {
                let (args, fl) = (&*y.args, &y.fl);
                // jd_rt_yield(th, cx.fr, argc, argv, flags), called directly
                for (i, &r) in args.iter().enumerate() {
                    a.load(RAX, REGS, rd(r));
                    a.store(RSP, 8 * i as i32, RAX);
                }
                a.mov_rr(RDI, TH);
                a.load(RSI, CX, o_fr);
                a.mov_ri(RDX, args.len() as u64);
                if args.is_empty() {
                    a.mov_ri(RCX, 0);
                } else {
                    a.mov_rr(RCX, RSP);
                }
                a.mov_ri(R8, *fl);
                a.call_m(G, gd(G_YIELD));
                a.cmp_ri(RAX, UNDEF_BITS as i32);
                a.jcc(Cc::E, exc_target(pc));
                a.store(REGS, rd(*d), RAX);
            }
            Op::Prop => a.jmp(exc_target(pc)),
            Op::FrameSet(_) | Op::FramePush(..) => return None,
            // Str, EnvGet/Set, Ivar*, ConstLex, Send, other Bin, Aset, Yield,
            // Arr, Gen, Raise, Throw
            _ => call_op!(pc),
        }
        if sz {
            size_note(op_name(op), a.len() - s0);
        }
    }
    let s0 = a.len();
    // BBV side exits: resume the activation in the interpreter at pc
    for (l, pc) in exits {
        a.bind(l);
        a.mov_ri(RSI, pc as u64);
        a.call_m(G, gd(G_EXIT));
        a.jmp(exit);
    }
    for (l, pc, wp) in ivmiss {
        a.bind(l);
        a.mov_rr(RDI, CX);
        a.mov_ri(RSI, (pc * std::mem::size_of::<Op>()) as u64);
        a.add_rr(RSI, OPS);
        a.mov_ri(RDX, wp);
        a.mov_ri(RAX, bl_ivar_miss as usize as u64);
        a.call_r(RAX);
        a.test_rr(RAX, RAX);
        a.jcc(Cc::E, exc_target(pc));
        a.jmp(labels[pc + 1]);
    }
    for (fl, l, pc) in floats {
        a.bind(fl);
        if let Op::Bin(k, d, _, _) = &ops[pc] {
            float_bin(&mut a, *k, *d, l);
        }
        a.jmp(labels[pc + 1]);
    }
    for (l, pc) in slow {
        a.bind(l);
        if let Op::Bin(k, d, x, y) = &ops[pc] {
            bin_call(&mut a, *k, *d, *x, *y, exc_target(pc));
        } else {
            call_op!(pc);
        }
        a.jmp(labels[pc + 1]);
    }
    if sz {
        size_note("(float+slow paths)", a.len() - s0);
    }
    let s0 = a.len();
    for (l, t) in backs {
        a.bind(l);
        a.mov_rr(RDI, CX);
        a.mov_ri(RSI, f as *const IFunc as u64);
        a.mov_ri(RDX, t as u64);
        a.call_m(G, gd(G_BLBACK));
        a.mov_ri(RCX, CONT);
        a.cmp_rr(RAX, RCX);
        a.jcc(Cc::NE, exit);
        a.jmp(labels[t]);
    }
    a.bind(exit_undef);
    a.mov_ri(RAX, UNDEF_EXIT.0);
    a.bind(exit);
    if out > 0 {
        a.add_ri(RSP, out);
    }
    a.pop(R15);
    a.pop(R14);
    a.pop(R13);
    a.pop(R12);
    a.pop(RBX);
    a.ret();
    if sz {
        size_note("(back edges+exit)", a.len() - s0);
    }
    let s0 = a.len();
    let fast = if fast_entry_ok(f, code) { Some(fast_entry(&mut a, f, code, body, trace_p)) } else { None };
    if sz {
        size_note("(fast entry)", a.len() - s0);
        let l0 = a.len();
        a.relax();
        size_note("(saved by relax: subtract)", l0 - a.len());
    }
    a.relax(); // branch shortening moves code: offsets after it
    let fast = fast.map(|l| a.offset(l));
    Some((a.finish(), fast))
}

/// rax = class of rsi (emit.rs `jd_class_of`): heap objects inline,
/// immediates (and 0) through the shared `G_CLSIMM` stub; clobbers rdx.
fn class_of(a: &mut Asm) {
    let imm = a.label();
    let have = a.label();
    a.test_ri(RSI, IMMEDIATE_MASK as i32);
    a.jcc(Cc::NE, imm);
    a.test_rr(RSI, RSI);
    a.jcc(Cc::E, imm);
    a.load(RAX, RSI, 8);
    a.jmp(have);
    a.bind(imm);
    a.call_m(G, gd(G_CLSIMM));
    a.bind(have);
}

/// `binop`'s generic part: the runtime operator entry, called directly.
fn bin_call(a: &mut Asm, k: BinK, d: R, x: R, y: R, exc: Label) {
    a.mov_rr(RDI, TH);
    a.load(RSI, REGS, rd(x));
    a.load(RDX, REGS, rd(y));
    a.call_m(G, gd(G_BIN + bin_idx(k)));
    a.cmp_ri(RAX, UNDEF_BITS as i32);
    a.jcc(Cc::E, exc);
    a.store(REGS, rd(d), RAX);
}

const FLONUM_ZERO_BITS: u64 = 0x8000_0000_0000_0002;

/// xmm = `Value(rax).as_flonum()` (rax a flonum); clobbers rdx, r8.
fn flo_decode(a: &mut Asm, x: u8) {
    let z = a.label();
    let done = a.label();
    a.mov_ri(R8, FLONUM_ZERO_BITS);
    a.cmp_rr(RAX, R8);
    a.jcc(Cc::E, z);
    a.mov_rr(RDX, RAX);
    a.shr_ri(RDX, 63);
    a.mov_ri(R8, 2);
    a.sub_rr(R8, RDX);
    a.mov_rr(RDX, RAX);
    a.and_ri(RDX, -4);
    a.or_rr(RDX, R8);
    a.ror_ri(RDX, 3);
    a.movq_xr(x, RDX);
    a.jmp(done);
    a.bind(z);
    a.mov_ri(RDX, 0);
    a.movq_xr(x, RDX);
    a.bind(done);
}

/// rax = Float value of xmm0 (flonum, or a heap Float via jd_rt_float_new).
fn flo_encode(a: &mut Asm) {
    let heap = a.label();
    let notfl = a.label();
    let done = a.label();
    a.movq_rx(RAX, 0);
    a.mov_ri(RDX, 0x3000_0000_0000_0000);
    a.cmp_rr(RAX, RDX);
    a.jcc(Cc::E, heap);
    a.mov_rr(RDX, RAX);
    a.shr_ri(RDX, 60);
    a.and_ri(RDX, 7);
    a.sub_ri(RDX, 3);
    a.and_ri(RDX, -2);
    a.jcc(Cc::NE, notfl);
    a.rol_ri(RAX, 3);
    a.and_ri(RAX, -2);
    a.mov_ri(RDX, FLONUM_FLAG);
    a.or_rr(RAX, RDX);
    a.jmp(done);
    a.bind(notfl);
    a.test_rr(RAX, RAX);
    a.jcc(Cc::NE, heap);
    a.mov_ri(RAX, FLONUM_ZERO_BITS);
    a.jmp(done);
    a.bind(heap);
    a.mov_rr(RDI, TH);
    a.call_m(G, gd(G_FLOATNEW));
    a.bind(done);
}

/// Operands in rax / rcx: `+ - * /` of a flonum and a flonum or fixnum
/// (either side), `< <= > >=` of two flonums (Float/Integer comparisons are
/// exact in Ruby: not done here), like the Float and Integer builtins;
/// else jump to `l`.
fn float_bin(a: &mut Asm, k: BinK, d: R, l: Label) {
    let arith = matches!(k, BinK::Add | BinK::Sub | BinK::Mul | BinK::Div);
    let yf = a.label();
    let yd = a.label();
    if arith {
        // fixnum receiver, flonum argument (Integer#+ etc. with a Float)
        let xf = a.label();
        a.test_ri(RAX, FIXNUM_FLAG as i32);
        a.jcc(Cc::E, xf);
        a.mov_rr(RDX, RCX);
        a.and_ri(RDX, FLONUM_MASK as i32);
        a.cmp_ri(RDX, FLONUM_FLAG as i32);
        a.jcc(Cc::NE, l);
        a.load(RDX, G, gd(G_REDEF));
        a.test32_mi(RDX, 0, REDEF_INT_ARITH);
        a.jcc(Cc::NE, l);
        a.sar_ri(RAX, 1);
        a.cvtsi2sd(0, RAX);
        a.mov_rr(RAX, RCX);
        a.jmp(yf);
        a.bind(xf);
    }
    a.mov_rr(RDX, RAX);
    a.and_ri(RDX, FLONUM_MASK as i32);
    a.cmp_ri(RDX, FLONUM_FLAG as i32);
    a.jcc(Cc::NE, l);
    a.load(RDX, G, gd(G_REDEF));
    a.test32_mi(RDX, 0, if arith { REDEF_FLOAT_ARITH } else { REDEF_FLOAT_CMP });
    a.jcc(Cc::NE, l);
    flo_decode(a, 0);
    a.mov_rr(RAX, RCX);
    a.test_ri(RAX, FIXNUM_FLAG as i32);
    a.jcc(Cc::E, yf);
    if arith {
        a.sar_ri(RAX, 1);
        a.cvtsi2sd(1, RAX);
        a.jmp(yd);
    } else {
        a.jmp(l);
    }
    a.bind(yf);
    a.mov_rr(RDX, RAX);
    a.and_ri(RDX, FLONUM_MASK as i32);
    a.cmp_ri(RDX, FLONUM_FLAG as i32);
    a.jcc(Cc::NE, l);
    flo_decode(a, 1);
    a.bind(yd);
    if arith {
        let op = match k {
            BinK::Add => 0x58,
            BinK::Mul => 0x59,
            BinK::Sub => 0x5c,
            _ => 0x5e,
        };
        a.sd_op(op, 0, 1);
        flo_encode(a);
        a.store(REGS, rd(d), RAX);
    } else {
        let (p, q, cc) = match k {
            BinK::Lt => (1, 0, Cc::A),
            BinK::Le => (1, 0, Cc::AE),
            BinK::Gt => (0, 1, Cc::A),
            _ => (0, 1, Cc::AE),
        };
        a.mov_ri(RDX, FALSE_BITS);
        a.mov_ri(R8, TRUE_BITS);
        a.ucomisd(p, q);
        a.cmov(cc, RDX, R8);
        a.store(REGS, rd(d), RDX);
    }
}

/// rax = `cx.env_at(hops)`.
fn env_at(a: &mut Asm, hops: u32) {
    if hops == NOH {
        a.load(RAX, CX, std::mem::offset_of!(Cx, myenv) as i32);
        env_fwd(a);
    } else {
        a.load(RAX, CX, std::mem::offset_of!(Cx, outer) as i32);
        env_fwd(a);
        for _ in 0..hops {
            a.load(RAX, RAX, ENV_PARENT_OFFSET as i32);
            env_fwd(a);
        }
    }
}

/// yj7: rax = `rt::env_live(rax)` (a materialised frame Env forwards; CHECK
/// mode verifies). Fast path: one byte test of the header's kind bits.
fn env_fwd(a: &mut Asm) {
    let ok = a.label();
    a.test32_mi(RAX, 4, ((rt::ENV_FWD | rt::ENV_CK) >> 32) as u32);
    a.jcc(Cc::E, ok);
    a.mov_rr(RDI, RAX);
    a.mov_ri(RAX, rt::jd_rt_env_fwd as extern "C" fn(Value) -> Value as usize as u64);
    a.call_r(RAX);
    a.bind(ok);
}

/// rax must be a plain Array (`class == Array`, Array index methods not
/// redefined), else jump to `l`. Leaves rdx = header flags.
fn ary_guard(a: &mut Asm, l: Label) {
    a.test_ri(RAX, IMMEDIATE_MASK as i32);
    a.jcc(Cc::NE, l);
    a.test_rr(RAX, RAX);
    a.jcc(Cc::E, l);
    a.load(RDX, G, gd(G_REDEF));
    a.test32_mi(RDX, 0, REDEF_ARRAY_INDEX);
    a.jcc(Cc::NE, l);
    a.load(RDX, G, gd(G_CORE));
    a.load(RDX, RDX, 8 * CC_ARRAY as i32);
    a.cmp_rm(RDX, RAX, 8);
    a.jcc(Cc::NE, l);
    a.load(RDX, RAX, 0);
    a.mov_rr(R11, RDX);
    a.and_ri(R11, KIND_MASK as i32);
    a.cmp_ri(R11, Kind::Array as i32);
    a.jcc(Cc::NE, l);
    // ax1: not SPARSE (runtime buf.rs ARY_SPARSE = 1 << 28)
    a.test_ri(RDX, 1 << 28);
    a.jcc(Cc::NE, l);
}

/// Guard of an inline ivar access through the SlotCache at `sc`: on a hit,
/// rax = self and rcx = address of the slot; else jumps to `l`.
fn ivar_guard(a: &mut Asm, sc: u64, l: Label, o_self: i32, set: bool) {
    a.load(RAX, CX, o_self);
    a.test_ri(RAX, IMMEDIATE_MASK as i32);
    a.jcc(Cc::NE, l);
    a.test_rr(RAX, RAX);
    a.jcc(Cc::E, l);
    a.mov_ri(R10, sc);
    a.load(RDX, RAX, 8);
    a.cmp_rm(RDX, R10, 0);
    a.jcc(Cc::NE, l);
    a.load(RCX, R10, 8);
    a.sub_ri(RCX, 1);
    a.load(RDX, RAX, 0);
    if set {
        a.test_ri(RDX, FL_FROZEN as i32);
        a.jcc(Cc::NE, l);
    }
    a.shr_ri(RDX, 32);
    a.cmp_rr(RCX, RDX);
    a.jcc(Cc::AE, l);
    a.shl_ri(RCX, 3);
    a.add_rr(RCX, RAX);
    a.add_ri(RCX, OBJ_SLOTS_OFFSET as i32);
}

/// The fast entry of `f` (see `fast_entry_ok`): a `JdFn` doing what
/// `tramp` -> `enter` -> `run_n` -> `exec` do for such a method, with the
/// frame, the `Cx` and the registers in its own native-stack frame, then
/// a call of the body. Anything unusual (pending compile results, tracing,
/// LLVM code installed, the promotion threshold reached, an arity
/// mismatch) jumps to `tramp` with the arguments untouched.
fn fast_entry(a: &mut Asm, f: &'static IFunc, code: &Code, body: Label, trace_p: u64) -> Label {
    let pf = &f.module().prog.funcs[f.fi as usize];
    let req = pf.params.req as usize;
    let entry = a.label();
    let fb = a.label();
    let ok = a.label();
    a.bind(entry);
    // rdi th, rsi self, rdx argc, rcx argv, r8 blk, r9 data: only rax/r10 used
    a.mov_ri(RAX, &PENDING as *const _ as u64);
    a.cmp8_mi(RAX, 0, 0);
    a.jcc(Cc::NE, fb);
    a.mov_ri(RAX, trace_p);
    // yj2: only events the interpreter fires itself force the slow entry
    a.test32_mi(RAX, 0, trace_code_events());
    a.jcc(Cc::NE, fb);
    a.mov_ri(RAX, &f.compiled as *const _ as u64);
    a.cmp_mi(RAX, 0, 0);
    a.jcc(Cc::NE, fb);
    a.cmp_ri(RDX, req as i32);
    a.jcc(Cc::NE, fb);
    a.mov_ri(RAX, &f.calls as *const _ as u64);
    a.load32(R10, RAX, 0);
    a.add32_ri(R10, 1);
    a.cmp32_ri(R10, call_threshold() as i32);
    a.jcc(Cc::E, fb);
    a.store32(RAX, 0, R10);
    a.jmp(ok);
    a.bind(fb);
    a.mov_ri(RAX, tramp as usize as u64);
    a.jmp_r(RAX);

    a.bind(ok);
    let o_cx = 0i32;
    let o_fr = ((std::mem::size_of::<Cx>() + 7) & !7) as i32;
    let o_rg = o_fr + FRAME_SIZE as i32;
    let size = ((o_rg as usize + 8 * code.nslots + 15) & !15) as i32;
    let cxo = |o: usize| o_cx + o as i32;
    let fro = |o: usize| o_fr + o as i32;
    a.push(RBP);
    a.mov_rr(RBP, RSP);
    a.sub_ri(RSP, size);
    // frame
    a.load(RAX, RDI, THREAD_FRAME_OFFSET as i32);
    a.store(RSP, fro(std::mem::offset_of!(Frame, prev)), RAX);
    a.store(RSP, fro(std::mem::offset_of!(Frame, self_)), RSI);
    a.store(RSP, fro(std::mem::offset_of!(Frame, data)), R9);
    a.store(RSP, fro(std::mem::offset_of!(Frame, blk)), R8);
    a.store_i32(RSP, fro(std::mem::offset_of!(Frame, env)), NIL_BITS as i32);
    a.mov_ri(RAX, &f.meta as *const FuncMeta as u64);
    a.store(RSP, fro(std::mem::offset_of!(Frame, meta)), RAX);
    a.store32_i(RSP, fro(std::mem::offset_of!(Frame, line)), pf.line);
    a.store32_i(RSP, fro(std::mem::offset_of!(Frame, flags)), 0);
    a.store_i32(RSP, fro(std::mem::offset_of!(Frame, specials)), NIL_BITS as i32);
    a.lea(RAX, RSP, o_fr);
    a.store(RDI, THREAD_FRAME_OFFSET as i32, RAX);
    // cx
    a.store(RSP, cxo(std::mem::offset_of!(Cx, th)), RDI);
    a.store(RSP, cxo(std::mem::offset_of!(Cx, fr)), RAX);
    a.store(RSP, cxo(std::mem::offset_of!(Cx, own)), RAX);
    a.store_i32(RSP, cxo(std::mem::offset_of!(Cx, ifrs)), 0);
    a.store(RSP, cxo(std::mem::offset_of!(Cx, self_)), RSI);
    a.store_i32(RSP, cxo(std::mem::offset_of!(Cx, myenv)), NIL_BITS as i32);
    a.store_i32(RSP, cxo(std::mem::offset_of!(Cx, outer)), NIL_BITS as i32);
    a.lea(RAX, RSP, o_rg);
    a.store(RSP, cxo(std::mem::offset_of!(Cx, regs)), RAX);
    a.mov_ri(RAX, f.module() as *const Module as u64);
    a.store(RSP, cxo(std::mem::offset_of!(Cx, m)), RAX);
    a.store_i32(RSP, cxo(std::mem::offset_of!(Cx, fi)), f.fi as i32);
    a.store_i32(RSP, cxo(std::mem::offset_of!(Cx, nregs)), code.nregs as i32);
    a.store_i32(RSP, cxo(std::mem::offset_of!(Cx, scratch)), (code.nregs + pf.params.slot_count() as usize) as i32);
    a.store_i32(RSP, cxo(std::mem::offset_of!(Cx, trace_binding)), NIL_BITS as i32);
    a.store32_i(RSP, cxo(std::mem::offset_of!(Cx, trace_call_pc)), NOH);
    a.store8_i(RSP, cxo(std::mem::offset_of!(Cx, osr_done)), 0);
    // registers: arguments, then nil
    for i in 0..req {
        a.load(RAX, RCX, 8 * i as i32);
        a.store(RSP, o_rg + 8 * i as i32, RAX);
    }
    a.mov_ri(RAX, NIL_BITS);
    let nil_n = code.nslots.saturating_sub(req);
    if nil_n >= 32 {
        // a store loop (16 bytes; `rep stosq` starts too slowly for these
        // counts: fib 155 vs 98 ms). th (rdi) is in cx.th and argv (rcx)
        // was read: both free
        let top = a.label();
        a.lea(RDI, RSP, o_rg + 8 * req as i32);
        a.mov_ri(RCX, nil_n as u64);
        a.bind(top);
        a.store(RDI, 0, RAX);
        a.add_ri(RDI, 8);
        a.sub_ri(RCX, 1);
        a.jcc(Cc::NE, top);
    } else {
        for i in req..code.nslots {
            a.store(RSP, o_rg + 8 * i as i32, RAX);
        }
    }
    a.mov_rr(RDI, RSP);
    a.mov_ri(RSI, 0);
    a.call_l(body);
    // like `exec`'s exit
    let done = a.label();
    let l1 = a.label();
    a.cmp8_mi(RSP, cxo(std::mem::offset_of!(Cx, osr_done)), 0);
    a.jcc(Cc::NE, done);
    a.mov_ri(RCX, UNDEF_EXIT.0);
    a.cmp_rr(RAX, RCX);
    a.jcc(Cc::NE, l1);
    a.mov_ri(RAX, UNDEF_BITS);
    a.bind(l1);
    a.load(RCX, RSP, cxo(std::mem::offset_of!(Cx, th)));
    a.load(RDX, RSP, fro(std::mem::offset_of!(Frame, prev)));
    a.store(RCX, THREAD_FRAME_OFFSET as i32, RDX);
    a.bind(done);
    a.mov_rr(RSP, RBP);
    a.pop(RBP);
    a.ret();
    entry
}

// `JDRUBY_BLSIZE=1`: generated bytes by op kind (before branch shortening)
// and part of the function, printed at exit (code-size diet).
static SIZES: std::sync::Mutex<Vec<(&'static str, usize, usize)>> = std::sync::Mutex::new(Vec::new());
fn size_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| {
        let on = std::env::var_os("JDRUBY_BLSIZE").is_some();
        if on {
            extern "C" {
                fn atexit(f: extern "C" fn()) -> i32;
            }
            unsafe { atexit(size_dump) };
        }
        on
    })
}
fn size_note(n: &'static str, b: usize) {
    let mut s = SIZES.lock().unwrap_or_else(|e| e.into_inner());
    match s.iter_mut().find(|e| e.0 == n) {
        Some(e) => {
            e.1 += 1;
            e.2 += b;
        }
        None => s.push((n, 1, b)),
    }
}
extern "C" fn size_dump() {
    let mut s = SIZES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    s.sort_by(|a, b| b.2.cmp(&a.2));
    for (n, c, b) in s {
        eprintln!("blsize {b:>10} bytes {c:>8}x {:>6.1} avg {n}", b as f64 / c as f64);
    }
}

// `JDRUBY_BLPROF=1`: count `bl_op` executions per op kind (slow paths and
// ops without inline code), printed to stderr at exit.
static PROF: std::sync::Mutex<Vec<(&'static str, u64, u64)>> = std::sync::Mutex::new(Vec::new());
fn prof_on() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| {
        let on = std::env::var_os("JDRUBY_BLPROF").is_some();
        if on {
            extern "C" {
                fn atexit(f: extern "C" fn()) -> i32;
            }
            unsafe { atexit(prof_dump) };
        }
        on
    })
}
#[cold]
fn prof(o: &Op) {
    let (n, k) = match o {
        Op::Send(s) => (op_name(o), s.name.0),
        Op::Bin(k, ..) => (
            match k {
                BinK::Add => "Bin +",
                BinK::Sub => "Bin -",
                BinK::Mul => "Bin *",
                BinK::Div => "Bin /",
                BinK::Mod => "Bin %",
                BinK::Lt => "Bin <",
                BinK::Le => "Bin <=",
                BinK::Gt => "Bin >",
                BinK::Ge => "Bin >=",
                BinK::Eq => "Bin ==",
                BinK::Ne => "Bin !=",
                BinK::Aref => "Bin []",
                BinK::Lshift => "Bin <<",
            },
            0,
        ),
        // yj1: which IR instruction a Gen* is (perf1: Gen* dominates Rails)
        Op::Gen(i) => {
            static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
            let s = format!("{i:?}");
            let v = s.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("?");
            let mut ns = NAMES.lock().unwrap_or_else(|e| e.into_inner());
            // entries are "Gen* <variant>" (leaked once per variant)
            let n = match ns.iter().find(|n| &n[5..] == v) {
                Some(n) => *n,
                None => {
                    let n: &'static str = Box::leak(format!("Gen* {v}").into_boxed_str());
                    ns.push(n);
                    n
                }
            };
            (n, 0)
        }
        o => (op_name(o), 0),
    };
    let mut p = PROF.lock().unwrap();
    match p.iter_mut().find(|e| e.0 == n && e.1 == k) {
        Some(e) => e.2 += 1,
        None => p.push((n, k, 1)),
    }
}
extern "C" fn prof_dump() {
    let mut p = PROF.lock().unwrap().clone();
    p.sort_by(|a, b| b.2.cmp(&a.2));
    for (n, k, c) in p.iter().take(25) {
        let nm = if *k != 0 { rt::sym::sym_str(Value(*k)) } else { "" };
        eprintln!("blprof {c:>12} {n} {nm}");
    }
}

/// Loop back edge to `target` (see `run`'s Jump/Br): CONT, or the final
/// result when the activation moved to OSR code.
unsafe extern "C" fn bl_back(cx: *mut Cx, f: *const IFunc, target: u64) -> u64 {
    let f: &'static IFunc = &*f;
    if back_edge(f) {
        if let Some(v) = osr(f, f.code(), &mut *cx, target as usize) {
            return v.0;
        }
    }
    CONT
}

/// Executes one op like `run` does; 0 when it raised (the caller takes the
/// op's exception path), else 1. Control-flow ops never come here.
/// Cold send sites (no cache entry at compile time) after this many
/// executions of them in one function trigger its one recompile.
const COLD_RECOMPILE: u32 = 64;

/// `bl_op` of a send site that had not run when its function was compiled
/// (only a slow path was emitted): after `COLD_RECOMPILE` such executions
/// the function is compiled once more, now with warm caches (fib: the
/// `fib(n-2)` site has not run at the 30th call, all made down `fib(n-1)`).
/// Activations running the old code finish there.
unsafe extern "C" fn bl_op_cold(cx: *mut Cx, op: *const Op) -> u64 {
    let f = (*cx).m.func((*cx).fi);
    let n = f.cold.fetch_add(1, Relaxed);
    if n + 1 == COLD_RECOMPILE {
        recompile(f);
    }
    bl_op(cx, op)
}

/// Older (class, index) pairs per BBV IvarGet site (chain depth = 1 + this = 8,
/// YJIT GET_IVAR_MAX_DEPTH).
const IV_WAYS: usize = 7;

/// BBV IvarGet miss: run the op (`bl_op` refills the site's SlotCache) and
/// keep the entry it replaced in a free way of the site's chain.
unsafe extern "C" fn bl_ivar_miss(cx: *mut Cx, op: *const Op, ways: *mut u64) -> u64 {
    let Op::IvarGet(_, ns) = &*op else { return bl_op(cx, op) };
    let sc = &ns.sc;
    let before = (*sc.get()).words;
    let r = bl_op(cx, op);
    let after = (*sc.get()).words;
    if bbv_exit::stats_on() {
        bbv_exit::IVAR_MISSES.fetch_add(1, Relaxed);
    }
    if before[0] != 0 && after[0] != before[0] {
        let w = std::slice::from_raw_parts_mut(ways, 2 * IV_WAYS);
        // fill free ways only (no eviction: a megamorphic site keeps its
        // first classes instead of thrashing, like YJIT's depth limit)
        if !w.chunks(2).any(|c| c[0] == before[0]) {
            if let Some(i) = (0..IV_WAYS).find(|&i| w[2 * i] == 0) {
                w[2 * i + 1] = before[1];
                w[2 * i] = before[0];
            }
        }
    }
    r
}

/// `JDRUBY_BBV=1`: recompile after a site became generic (bbv_exit); unlike
/// `recompile` not limited to once (bbv_exit bounds the count).
#[inline(never)]
fn recompile_bbv(f: &'static IFunc) {
    let old = f.bl.load(Relaxed);
    if old <= 1 || cur_tier() == 0 {
        return;
    }
    let oldx = f.blx.load(Relaxed);
    f.bl.store(0, Relaxed);
    compile(f);
    if f.bl.load(Relaxed) <= 1 {
        f.bl.store(old, Relaxed);
        f.blx.store(oldx, Relaxed);
    }
}

/// The one recompile of `f` (see `bl_op_cold`).
#[inline(never)]
fn recompile(f: &'static IFunc) {
    let old = f.bl.load(Relaxed);
    if old <= 1 || cur_tier() == 0 {
        return;
    }
    f.bl.store(0, Relaxed);
    compile(f);
    if f.bl.load(Relaxed) <= 1 {
        f.bl.store(old, Relaxed); // keep the old code
    }
}

unsafe extern "C" fn bl_op(cx: *mut Cx, op: *const Op) -> u64 {
    if prof_on() {
        prof(&*op);
    }
    let cx = &mut *cx;
    let th = cx.th;
    macro_rules! chk {
        ($v:expr) => {{
            let v = $v;
            if v.is_undef() {
                return 0;
            }
            v
        }};
    }
    match &*op {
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
                    return 1;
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
                    return 1;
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
            let (b, name, c) = (&ss.b, &ss.name, &ss.c);
            let v = chk!(ic_const::scoped_get(th, cx.g(*b), *name, c.get()));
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
        Op::IsType(d, s, t) => cx.s(*d, Value::from_bool(crate::is_type(cx.g(*s), *t))),
        Op::Position(n) => (*cx.fr).line = *n,
        Op::Line(n) => {
            (*cx.fr).line = *n;
            if rt::trace_on(rt::trace_ev::LINE) {
                chk!(crate::trace_frame_event(cx, rt::trace_ev::LINE, NIL));
            }
        }
        Op::Coverage(counter) => crate::coverage::hit(cx, *counter),
        Op::Poll => {
            if std::ptr::read_volatile(&(*th).interrupt) != 0 {
                chk!(rt::jd_rt_poll(th));
            }
        }
        Op::Gen(i) => {
            if gen(cx, i).is_undef() {
                return 0;
            }
        }
        Op::Raise(r) => {
            rt::jd_rt_raise(th, cx.g(*r));
            return 0;
        }
        Op::Throw(k, r) => {
            rt::jd_rt_throw(th, cx.fr, *k, cx.g(*r));
            return 0;
        }
        Op::Prop => return 0,
        Op::FrameSet(_) | Op::FramePush(..) | Op::Jump(_) | Op::Br(..) | Op::BrUndef(..) | Op::Ret(_) => {
            eprintln!("jdruby: baseline: control op in bl_op");
            std::process::abort()
        }
    }
    1
}
