//! Method inlining on the IR (cg4).
//!
//! Candidates are resolved by name: a call `recv.m(args)` is inlined when the
//! program defines exactly one thing named `m` (a `def`, or an
//! `attr_reader`/`attr_accessor`), whatever the receiver. Correctness does not
//! depend on that guess: every inlined body sits behind an `InlineCheck`
//! (resolved method entry of `recv.m` is that `def`'s function / that
//! accessor; cached per site on receiver class + method serial, so
//! redefinition, subclasses, `prepend`, singleton methods and
//! `method_missing` all take the miss path) and the miss path is the
//! original `Send`, after which both paths rejoin.
//!
//! `cls.new(args)` becomes `NewCheck` (plain-object class, builtin
//! `Class#new`, `initialize` is the unique `def initialize`) + `NewObj` +
//! the inlined `initialize` body; only for constructors that cannot raise
//! (ivar stores into the fresh object, moves, literals), so no frame of
//! `Class#new`/`initialize` can ever be observed.
//!
//! Frames: an inlined method body runs under a virtual frame
//! (`FramePush`/`FrameSet`, filled like the callee's own frame: meta, self,
//! data = method entry, blk = nil), so backtraces, `caller`, cref-based
//! constant lookup and `__method__` see exactly what an out-of-line call
//! would show. Attribute readers and non-raising constructors push nothing
//! (they cannot observe or raise).
//!
//! Refused (left as calls): callers' blocks inside `begin/rescue/ensure` or
//! with a literal-block handler, callees with handlers, env slots /
//! `binding` / `eval`, `yield`, `super`, blocks, non-simple parameters,
//! splat/kwargs/block arguments at the site, non-local exits, self-recursion,
//! bodies over `MAX_CALLEE` instructions, nesting deeper than `MAX_DEPTH`.
//!
//! Self-recursion (cg7, `JDRUBY_SELFINL=1`, default off): a recursive method
//! gets one level of itself inlined at its own `fcall` sites (the copy keeps
//! its recursive calls as calls). fib(32) in-process 31.6 -> 24.8 ms, but the
//! module doubles (35 -> 64 KB IR, compile 27 -> ~50 ms), so wall time on
//! bench/ got worse (fib.rb 0.084 -> 0.088 s, binary_trees 0.708 -> 0.721).

use jdruby_ir::*;
use crate::types::Ty;
use std::collections::HashMap;

fn is_operator(n: &str) -> bool {
    n.bytes().next().is_some_and(|c| !c.is_ascii_alphabetic() && c != b'_')
}

const MAX_CALLEE: usize = 40;
const MAX_DEPTH: u32 = 3;
const MAX_GROWTH: usize = 600;
/// Budget units charged per inlined call site (see `inline_calls`).
const SITE_COST: usize = 12;

fn growth_limit() -> usize {
    std::env::var("JDRUBY_INLINE_GROWTH").ok().and_then(|v| v.parse().ok()).unwrap_or(MAX_GROWTH)
}

pub struct Defs {
    /// Unique definition per method name.
    by_name: HashMap<SymId, Callee>,
    new_sym: Option<SymId>,
    init: Option<FuncId>,
}

fn sym_named(p: &Program, s: &str) -> Option<SymId> {
    p.symbols.iter().position(|x| x == s).map(|i| SymId(i as u32))
}

impl Defs {
    pub fn find(p: &mut Program) -> Defs {
        let mut seen: HashMap<SymId, Vec<Callee>> = HashMap::new();
        let mut attrs: Vec<(String, bool, bool)> = vec![];
        for f in &p.funcs {
            let mut syms: HashMap<Reg, SymId> = HashMap::new();
            for b in &f.blocks {
                for i in &b.insts {
                    match i {
                        Inst::Sym(r, s) => {
                            syms.insert(*r, *s);
                        }
                        // a lazy-def stub (cg24) has no body here: never a unique target
                        Inst::DefMethod { name, func, .. } | Inst::DefSingletonMethod { name, func, .. } if p.is_lazy_stub(func.0) => {
                            seen.entry(*name).or_default().extend([Callee::AttrWriter(*name); 2])
                        }
                        Inst::DefMethod { name, func, .. } => seen.entry(*name).or_default().push(Callee::Func(*func)),
                        Inst::DefSingletonMethod { name, func, .. } => {
                            seen.entry(*name).or_default().push(Callee::Func(*func))
                        }
                        Inst::Send { name, args, .. } if f.kind == FuncKind::ClassBody => {
                            let n = p.symbols[name.0 as usize].as_str();
                            let (r, w) = match n {
                                "attr_reader" => (true, false),
                                "attr_writer" => (false, true),
                                "attr_accessor" => (true, true),
                                _ => continue,
                            };
                            for a in args {
                                match syms.get(a) {
                                    Some(s) => attrs.push((p.symbols[s.0 as usize].clone(), r, w)),
                                    None => attrs.push((String::new(), r, w)),
                                }
                            }
                        }
                        Inst::Alias { new, .. } => seen.entry(*new).or_default().extend([Callee::AttrWriter(*new); 2]),
                        _ => {}
                    }
                }
            }
        }
        for (n, r, w) in attrs {
            if n.is_empty() {
                continue;
            }
            let iv = p.sym(&format!("@{n}"));
            if r {
                let s = p.sym(&n);
                seen.entry(s).or_default().push(Callee::AttrReader(iv));
            }
            if w {
                let s = p.sym(&format!("{n}="));
                seen.entry(s).or_default().push(Callee::AttrWriter(iv));
            }
        }
        // names reached by define_method / alias_method / method_missing are
        // still guarded; uniqueness only picks the likely target
        let by_name: HashMap<SymId, Callee> =
            seen.into_iter().filter(|(_, v)| v.len() == 1).map(|(k, v)| (k, v[0])).collect();
        let init = sym_named(p, "initialize").and_then(|s| match by_name.get(&s) {
            Some(Callee::Func(f)) => Some(*f),
            _ => None,
        });
        Defs { by_name, new_sym: sym_named(p, "new"), init }
    }
}

/// Method names whose behaviour depends on the caller's frame or locals.
fn frame_sensitive(n: &str) -> bool {
    matches!(
        n,
        "binding" | "eval" | "local_variables" | "block_given?" | "iterator?" | "__method__" | "__callee__"
            | "caller" | "caller_locations" | "instance_eval" | "instance_exec" | "class_eval" | "module_eval"
            | "require" | "require_relative" | "load" | "proc" | "lambda" | "raise" | "fail" | "set_trace_func"
    )
}

/// `raise X, ...` / `fail X, ...` as a plain fcall with explicit arguments.
fn raise_with_args(p: &Program, i: &Inst) -> bool {
    matches!(i, Inst::Send { name, blk: None, flags, args, .. }
        if flags.fcall && !flags.splat && !args.is_empty()
            && matches!(p.symbols[name.0 as usize].as_str(), "raise" | "fail"))
}

fn size(f: &Function) -> usize {
    f.blocks.iter().map(|b| b.insts.len() + 1).sum()
}

/// Can `f` be inlined at a site with `argc` plain arguments?
fn inlinable(p: &Program, f: &Function, argc: usize) -> bool {
    inlinable_y(p, f, argc, None)
}

/// Literal block `bf` whose body can be inlined at a `yield`: plain
/// parameters, no env of its own, no handlers, only `next`/`break`/raise
/// exits, no constant lookup (its cref would come from a Proc).
fn block_ok(p: &Program, bf: FuncId) -> bool {
    let f = &p.funcs[bf.0 as usize];
    if f.kind != FuncKind::Block || !f.params.is_simple() || !f.env_slots.is_empty() || f.full_env || size(f) > MAX_CALLEE {
        return false;
    }
    f.blocks.iter().all(|b| {
        b.handler.is_none()
            && matches!(
                b.term,
                Term::Jump(_) | Term::Branch { .. } | Term::Return(_) | Term::Raise(_) | Term::Throw { kind: ThrowKind::Break, .. }
            )
            && b.insts.iter().all(|i| match i {
                Inst::Send { name, blk, flags, .. } => {
                    blk.is_none() && !flags.splat && !frame_sensitive(&p.symbols[name.0 as usize])
                }
                Inst::EnvGet { depth, .. } | Inst::EnvSet { depth, .. } => *depth >= 1,
                Inst::ConstGet { .. } | Inst::IvarGet { .. } | Inst::IvarSet { .. } => false,
                i => simple_inst(i),
            })
    })
}

fn simple_inst(i: &Inst) -> bool {
    matches!(
        i,
        Inst::Nil(_)
            | Inst::True(_)
            | Inst::False(_)
            | Inst::SelfVal(_)
            | Inst::Int(..)
            | Inst::Float(..)
            | Inst::BigInt(..)
            | Inst::Sym(..)
            | Inst::Str { .. }
            | Inst::Move { .. }
            | Inst::GvarGet { .. }
            | Inst::GvarSet { .. }
            | Inst::Array { .. }
            | Inst::Hash { .. }
            | Inst::Range { .. }
            | Inst::StrConcat { .. }
            | Inst::Not { .. }
            | Inst::IsNil { .. }
            | Inst::IsType { .. }
            | Inst::Line(_) | Inst::Position(_)
            | Inst::Poll
    )
}

fn self_inline() -> bool {
    std::env::var("JDRUBY_SELFINL").as_deref() == Ok("1")
}
fn dp_ok(d: u32) -> bool {
    d == 0
}
/// Self-inlining candidate: everything `inlinable_y` demands except the
/// recursion refusal.
fn inlinable_self(p: &Program, f: &Function) -> bool {
    inlinable_y_impl(p, f, f.params.req as usize, None, true)
}

fn inlinable_y(p: &Program, f: &Function, argc: usize, yield_arity: Option<u32>) -> bool {
    inlinable_y_impl(p, f, argc, yield_arity, false)
}

fn inlinable_y_impl(p: &Program, f: &Function, argc: usize, yield_arity: Option<u32>, rec_ok: bool) -> bool {
    // `never_inline def` / `inline def` hints (docs/annotations.md)
    let hints = p.annot_of(f).map_or(0, |a| a.hints);
    if hints & jdruby_ir::HINT_NEVER_INLINE != 0 {
        return false;
    }
    let max = if hints & jdruby_ir::HINT_INLINE != 0 { MAX_CALLEE * 4 } else { MAX_CALLEE };
    // blocks that raise (`raise X, msg`: the cold path of a `#:` signature
    // check, guard clauses) do not count against the callee size
    let hot: usize = f.blocks.iter().filter(|b| !b.insts.iter().any(|i| raise_with_args(p, i))).map(|b| b.insts.len() + 1).sum();
    if f.kind != FuncKind::Method
        || !f.params.is_simple()
        || f.params.req as usize != argc
        || !f.env_slots.is_empty()
        || f.full_env
        || f.catches_return
        || hot > max
    {
        return false;
    }
    // recursive methods: inlining one level only adds code (fib, trees)
    if !rec_ok && f.blocks.iter().any(|b| b.insts.iter().any(|i| matches!(i, Inst::Send { name, flags, .. } if flags.fcall && p.symbols[name.0 as usize] == f.name))) {
        return false;
    }
    for b in &f.blocks {
        if b.handler.is_some() {
            return false;
        }
        if !matches!(b.term, Term::Jump(_) | Term::Branch { .. } | Term::Return(_) | Term::Raise(_)) {
            return false;
        }
        for i in &b.insts {
            let ok = match i {
                // `raise X, msg` with explicit arguments reads nothing of the
                // caller; the inlined body runs under its virtual frame, so the
                // backtrace is the one an out-of-line call shows
                i if raise_with_args(p, i) => true,
                Inst::Send { name, blk, flags, .. } => {
                    blk.is_none() && !flags.splat && !frame_sensitive(&p.symbols[name.0 as usize])
                }
                Inst::Nil(_) | Inst::True(_) | Inst::False(_) | Inst::SelfVal(_) | Inst::Int(..) | Inst::Float(..) => {
                    true
                }
                Inst::BigInt(..) | Inst::Sym(..) | Inst::Str { .. } | Inst::Move { .. } => true,
                Inst::IvarGet { .. } | Inst::IvarSet { .. } | Inst::GvarGet { .. } | Inst::GvarSet { .. } => true,
                Inst::ConstGet { .. } | Inst::Array { .. } | Inst::Hash { .. } | Inst::Range { .. } => true,
                Inst::StrConcat { .. } | Inst::Not { .. } | Inst::IsNil { .. } | Inst::IsType { .. } | Inst::Line(_) | Inst::Position(_) | Inst::Poll => true,
                Inst::ArrayPush { .. } | Inst::ArrayConcat { .. } | Inst::Splat { .. } | Inst::StrToSym { .. } => true,
                Inst::InlineCheck { .. } | Inst::NewCheck { .. } | Inst::NewObj { .. } => true,
                Inst::IvarGetOf { .. } | Inst::IvarSetOf { .. } | Inst::FramePush { .. } | Inst::FrameSet { .. } => true,
                Inst::Yield { args, flags, .. } => {
                    yield_arity == Some(args.len() as u32) && !flags.splat && !flags.kwargs
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
    }
    true
}

/// Constructor body that cannot raise or observe anything.
fn quiet_ctor(f: &Function) -> bool {
    quiet_ctor_skip(f, &[])
}

/// `quiet_ctor` at a site whose arguments are `args` in caller `blocks`:
/// a `#:` entry check (`IsType` of a parameter + branch to its raising
/// block) whose argument is a literal of that type at this site cannot fail;
/// its fail block is ignored, and `fold_type_checks` removes it after the
/// inlining.
fn quiet_ctor_at(f: &Function, blocks: &[Block], cparams: usize, args: &[Reg]) -> bool {
    let mut skip = vec![];
    for b in &f.blocks {
        if let (Some(Inst::IsType { dst, src, ty }), Term::Branch { cond, els, .. }) = (b.insts.last(), &b.term) {
            if cond == dst
                && (*src as usize) < args.len()
                && crate::lit_ty(blocks, cparams, args[*src as usize]) == Some(*ty)
            {
                skip.push(els.0 as usize);
            }
        }
    }
    quiet_ctor_skip(f, &skip)
}

fn quiet_ctor_skip(f: &Function, skip: &[usize]) -> bool {
    f.blocks.iter().enumerate().filter(|(bi, _)| !skip.contains(bi)).all(|(_, b)| {
        matches!(b.term, Term::Jump(_) | Term::Return(_) | Term::Branch { .. })
            && b.insts.iter().all(|i| {
                matches!(
                    i,
                    Inst::IvarSet { .. }
                        | Inst::Move { .. }
                        | Inst::Nil(_)
                        | Inst::True(_)
                        | Inst::False(_)
                        | Inst::Int(..)
                        | Inst::Float(..)
                        | Inst::Sym(..)
                        | Inst::Line(_) | Inst::Position(_)
                        | Inst::Poll
                        | Inst::Array { .. }
                        | Inst::SelfVal(_)
                        | Inst::IsType { .. }
                )
            })
    })
}

enum Plan {
    Call(Callee),
    New(FuncId),
}

pub fn inline_calls(p: &mut Program, d: &Defs) {
    if std::env::var("JDRUBY_INLINE").as_deref() == Ok("0") {
        return;
    }
    // Program-wide size budget: inlined code may add at most a quarter of
    // the program's instructions (min. 300), so compile time stays within
    // ~1.3x of the uninlined program (typed versions multiply what is added).
    let total: usize = p.funcs.iter().flat_map(|f| f.blocks.iter()).map(|b| b.insts.len() + 1).sum();
    let mut budget = program_budget(total);
    for fi in 0..p.funcs.len() {
        let k = p.funcs[fi].kind;
        if matches!(k, FuncKind::Eval) || p.funcs[fi].full_env {
            continue;
        }
        if budget == 0 {
            break;
        }
        inline_into(p, fi, d, &mut budget);
    }
}

/// Inlines into function `fi` only, with the budget of the whole program.
pub fn inline_one(p: &mut Program, fi: usize, d: &Defs) {
    if std::env::var("JDRUBY_INLINE").as_deref() == Ok("0") {
        return;
    }
    let total: usize = p.funcs.iter().flat_map(|f| f.blocks.iter()).map(|b| b.insts.len() + 1).sum();
    let mut budget = program_budget(total);
    inline_into(p, fi, d, &mut budget);
}

fn program_budget(total: usize) -> usize {
    std::env::var("JDRUBY_INLINE_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or((total / 4).max(300))
}

/// The function has a loop whose code uses Float-typed registers (typed
/// float versions): inlining into it lost on nbody (3.0 s inlined vs 2.45 s
/// not, same run: the guards and kept calls split the typed versions).
fn float_loop(f: &Function, info: &crate::types::FnInfo) -> bool {
    info.worth
        && f.blocks.iter().enumerate().any(|(b, bl)| {
            info.in_loop[b]
                && bl.insts.iter().any(|i| {
                    let mut hit = false;
                    i.clone().map_regs(&mut |r| {
                        hit |= info.hint.get(r as usize) == Some(&Ty::Float);
                        r
                    });
                    hit
                })
        })
}

fn inline_into(p: &mut Program, fi: usize, d: &Defs, budget: &mut usize) {
    if crate::types::huge(&p.funcs[fi]) {
        return;
    }
    let info0 = crate::types::analyze(p, &p.funcs[fi]);
    if std::env::var_os("JDRUBY_INLINE_FLOATLOOP").is_none() && float_loop(&p.funcs[fi], &info0) {
        return;
    }
    let mut hints = info0.hint;
    // run-once code: only `new` and accessors outside loops (cheap, and they
    // feed scalar replacement); method bodies only on cycles
    let mut hot: Vec<bool> = if matches!(p.funcs[fi].kind, FuncKind::Top | FuncKind::ClassBody) {
        info0.in_loop.clone()
    } else {
        vec![true; p.funcs[fi].blocks.len()]
    };
    hints.resize(p.funcs[fi].nregs as usize, Ty::Unknown);
    // self-recursive methods: one level of the method inlined into itself
    // (the copy keeps its recursive calls as calls: `chain`)
    let own = if self_inline() && p.funcs[fi].kind == FuncKind::Method && inlinable_self(p, &p.funcs[fi]) {
        Some(p.funcs[fi].clone())
    } else {
        None
    };
    let mut blocks = std::mem::take(&mut p.funcs[fi].blocks);
    let mut nregs = p.funcs[fi].nregs;
    let mut slots = blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| if let Inst::FramePush { slot, .. } = i { Some(slot + 1) } else { None })
        .max()
        .unwrap_or(0);
    let mut depth: Vec<u32> = vec![0; blocks.len()];
    let mut frame: Vec<Option<u32>> = vec![None; blocks.len()];
    let mut chain: Vec<Vec<FuncId>> = vec![vec![]; blocks.len()];
    let mut grown = 0usize;
    let mut bi = 0;
    while bi < blocks.len() {
        if blocks[bi].handler.is_some() || depth[bi] >= MAX_DEPTH || grown > growth_limit() || grown >= *budget {
            bi += 1;
            continue;
        }
        let mut hit = None;
        let mut lit: Option<FuncId> = None;
        for (k, i) in blocks[bi].insts.iter().enumerate() {
            // `m(args) { |x| ... }` with a yielding method: method and block
            // body both inlined (only at the top level of the block's
            // lexical parent, so its env accesses map one level down)
            if let Inst::Send { args, blk: Some(BlockArg::Literal(bf)), flags, name, .. } = i {
                if !flags.splat && !flags.kwargs && depth[bi] == 0 && p.funcs[bf.0 as usize].parent == Some(FuncId(fi as u32)) {
                    if let Some(Callee::Func(c)) = d.by_name.get(name) {
                        let cf = &p.funcs[c.0 as usize];
                        let arity = p.funcs[bf.0 as usize].params.req;
                        if c.0 as usize != fi && inlinable_y(p, cf, args.len(), Some(arity)) && block_ok(p, *bf) {
                            hit = Some((k, Plan::Call(Callee::Func(*c))));
                            lit = Some(*bf);
                            break;
                        }
                    }
                }
                continue;
            }
            if let Inst::Send { args, blk: None, flags, name, recv, .. } = i {
                if flags.splat || flags.kwargs {
                    continue;
                }
                if Some(*name) == d.new_sym {
                    if let Some(init) = d.init {
                        let f = &p.funcs[init.0 as usize];
                        // not into `initialize` itself (`X.new` inside it)
                        let cparams = p.funcs[fi].params.slot_count() as usize;
                        if init.0 as usize != fi
                            && inlinable(p, f, args.len())
                            && (quiet_ctor(f) || quiet_ctor_at(f, &blocks, cparams, args))
                        {
                            hit = Some((k, Plan::New(init)));
                            break;
                        }
                    }
                    continue;
                }
                match d.by_name.get(name) {
                    Some(Callee::Func(c))
                        if (c.0 as usize != fi || (own.is_some() && flags.fcall && dp_ok(depth[bi])))
                            && hot[bi]
                            && !chain[bi].contains(c)
                            && !(is_operator(&p.symbols[name.0 as usize])
                                && (hints.get(*recv as usize).copied().unwrap_or(Ty::Unknown) != Ty::Unknown
                                    || numeric_literal(&blocks[bi].insts[..k], args.first().copied())
                                    || numeric_ish(p, &blocks[bi].insts[..k], *recv))) =>
                    {
                        let cfn = if c.0 as usize == fi { own.as_ref().unwrap() } else { &p.funcs[c.0 as usize] };
                        if c.0 as usize == fi && cfn.params.req as usize == args.len() || inlinable(p, cfn, args.len()) {
                            hit = Some((k, Plan::Call(Callee::Func(*c))));
                            break;
                        }
                    }
                    Some(Callee::AttrReader(iv)) if args.is_empty() => {
                        hit = Some((k, Plan::Call(Callee::AttrReader(*iv))));
                        break;
                    }
                    _ => {}
                }
            }
        }
        let Some((k, plan)) = hit else {
            bi += 1;
            continue;
        };
        // split: bi = insts[..k] + check, M = the Send, J = the rest
        let rest: Vec<Inst> = blocks[bi].insts.split_off(k + 1);
        let send = blocks[bi].insts.pop().unwrap();
        let Inst::Send { dst, recv, args, flags, name, .. } = send.clone() else { unreachable!() };
        let term = std::mem::take(&mut blocks[bi].term);
        let m_id = blocks.len();
        let j_id = m_id + 1;
        let h_id = m_id + 2;
        let fr = frame[bi];
        let dp = depth[bi];
        blocks.push(Block { insts: vec![send], term: Term::Jump(BlockId(j_id as u32)), handler: None });
        blocks.push(Block { insts: rest, term, handler: None });
        // the miss block keeps the plain call (never inlined again)
        depth.extend([MAX_DEPTH, dp]);
        let hb = hot[bi];
        hot.extend([hb, hb]);
        let ch = chain[bi].clone();
        chain.extend([ch.clone(), ch.clone()]);
        frame.extend([fr, fr]);
        let c = nregs;
        let sr = nregs + 1;
        nregs += 2;
        hints.extend([Ty::Unknown, Ty::Unknown]);
        // a site costs far more emitted code than its HIR (guard, the kept
        // call as fallback, typed versions of both): measured ~1 KB LLVM IR
        grown += SITE_COST;
        let check = match plan {
            Plan::Call(callee) => Inst::InlineCheck { dst: c, recv, name, callee, fcall: flags.fcall, of_class: false },
            Plan::New(init) => Inst::NewCheck { dst: c, cls: recv, init },
        };
        blocks[bi].insts.push(check);
        blocks[bi].term = Term::Branch { cond: c, then: BlockId(h_id as u32), els: BlockId(m_id as u32) };
        let j = BlockId(j_id as u32);
        match plan {
            Plan::Call(Callee::AttrReader(iv)) | Plan::Call(Callee::AttrWriter(iv)) => {
                blocks.push(Block { insts: vec![Inst::IvarGetOf { dst, obj: recv, name: iv }], term: Term::Jump(j), handler: None });
                depth.push(dp);
                hot.push(hb);
                chain.push(ch.clone());
                frame.push(fr);
                grown += 1;
            }
            Plan::Call(Callee::Func(cf)) | Plan::New(cf) => {
                let is_new = matches!(plan, Plan::New(_));
                let callee = if cf.0 as usize == fi { own.as_ref().unwrap() } else { &p.funcs[cf.0 as usize] };
                let base = nregs;
                nregs += callee.nregs;
                let ch_hints = crate::types::analyze(p, callee).hint;
                hints.extend((0..callee.nregs as usize).map(|r| ch_hints.get(r).copied().unwrap_or(Ty::Unknown)));
                let slot = if is_new { None } else { Some(slots) };
                if !is_new {
                    slots += 1;
                }
                // prologue
                let mut pro = vec![];
                if is_new {
                    pro.push(Inst::NewObj { dst: sr, cls: recv });
                } else {
                    pro.push(Inst::Move { dst: sr, src: recv });
                }
                for (i, a) in args.iter().enumerate() {
                    pro.push(Inst::Move { dst: base + i as u32, src: *a });
                }
                for r in maybe_undef(callee) {
                    pro.push(Inst::Nil(base + r));
                }
                if let Some(s) = slot {
                    pro.push(Inst::FramePush { slot: s, func: cf, recv: sr, data: c });
                }
                let cb0 = blocks.len() as u32 + 1;
                blocks.push(Block { insts: pro, term: Term::Jump(BlockId(cb0)), handler: None });
                depth.push(dp);
                hot.push(hb);
                chain.push(ch.clone());
                let mut inner_chain = ch.clone();
                inner_chain.push(cf);
                frame.push(fr);
                let inner_fr = slot.or(fr);
                let sbase = slots;
                let mut max_inner = 0;
                for cb in &callee.blocks {
                    let mut insts = Vec::with_capacity(cb.insts.len() + 2);
                    for i0 in &cb.insts {
                        let mut i = i0.clone();
                        match i0 {
                            Inst::SelfVal(x) => i = Inst::Move { dst: base + *x, src: sr },
                            Inst::IvarGet { dst: x, name } => i = Inst::IvarGetOf { dst: base + *x, obj: sr, name: *name },
                            Inst::IvarSet { name, src } => i = Inst::IvarSetOf { obj: sr, name: *name, src: base + *src },
                            // no frame of its own: must not touch the caller's line
                            Inst::Poll | Inst::Line(_) | Inst::Position(_) if is_new => continue,
                            _ => {
                                i.map_regs(&mut |r| base + r);
                                match &mut i {
                                    Inst::FramePush { slot: s, .. } => {
                                        max_inner = max_inner.max(*s + 1);
                                        *s += sbase;
                                    }
                                    Inst::FrameSet { slot: s } => *s = Some(s.map(|x| x + sbase).unwrap_or_else(|| slot.unwrap())),
                                    _ => {}
                                }
                            }
                        }
                        insts.push(i);
                    }
                    let mut t = cb.term.clone();
                    match t {
                        Term::Return(r) => {
                            if is_new {
                                insts.push(Inst::Move { dst, src: sr });
                            } else {
                                insts.push(Inst::Move { dst, src: base + r });
                                insts.push(Inst::FrameSet { slot: fr });
                            }
                            t = Term::Jump(j);
                        }
                        _ => t.map(&mut |r| base + r, &mut |b| BlockId(b.0 + cb0)),
                    }
                    grown += insts.len() + 1;
                    blocks.push(Block { insts, term: t, handler: None });
                    depth.push(dp + 1);
                    hot.push(hb);
                    chain.push(inner_chain.clone());
                    frame.push(inner_fr);
                }
                slots += max_inner;
                if let Some(bf) = lit {
                    // yield -> the literal block's body, under its own frame
                    let bfn = &p.funcs[bf.0 as usize];
                    let me_self = nregs;
                    let nilr = nregs + 1;
                    nregs += 2;
                    hints.extend([Ty::Unknown, Ty::Unknown]);
                    let pro_b = cb0 as usize - 1;
                    blocks[pro_b].insts.insert(0, Inst::SelfVal(me_self));
                    blocks[pro_b].insts.insert(1, Inst::Nil(nilr));
                    let mut work: Vec<usize> = (cb0 as usize..cb0 as usize + callee.blocks.len()).collect();
                    let mut bchain = inner_chain.clone();
                    bchain.push(bf);
                    while let Some(xb) = work.pop() {
                        let Some(k) = blocks[xb].insts.iter().position(|i| matches!(i, Inst::Yield { .. })) else {
                            continue;
                        };
                        let rest = blocks[xb].insts.split_off(k + 1);
                        let Some(Inst::Yield { dst: ydst, args: yargs, .. }) = blocks[xb].insts.pop() else { unreachable!() };
                        let term = std::mem::take(&mut blocks[xb].term);
                        let yc = blocks.len();
                        blocks.push(Block { insts: rest, term, handler: None });
                        depth.push(dp + 1);
                        hot.push(hb);
                        chain.push(inner_chain.clone());
                        frame.push(inner_fr);
                        work.push(yc);
                        let bslot = slots;
                        slots += 1;
                        let bbase = nregs;
                        nregs += bfn.nregs;
                        hints.extend((0..bfn.nregs).map(|_| Ty::Unknown));
                        let mut pro = vec![];
                        for (i, a) in yargs.iter().enumerate() {
                            pro.push(Inst::Move { dst: bbase + i as u32, src: *a });
                        }
                        for r in maybe_undef(bfn) {
                            pro.push(Inst::Nil(bbase + r));
                        }
                        pro.push(Inst::FramePush { slot: bslot, func: bf, recv: me_self, data: nilr });
                        let bb0 = blocks.len() as u32 + 1;
                        blocks[xb].term = Term::Jump(BlockId(bb0 - 1));
                        blocks.push(Block { insts: pro, term: Term::Jump(BlockId(bb0)), handler: None });
                        depth.push(dp + 2);
                        hot.push(hb);
                        chain.push(bchain.clone());
                        frame.push(inner_fr);
                        for cb in &bfn.blocks {
                            let mut insts = Vec::with_capacity(cb.insts.len() + 2);
                            for i0 in &cb.insts {
                                let mut i = i0.clone();
                                match i0 {
                                    Inst::SelfVal(x) => i = Inst::Move { dst: bbase + *x, src: me_self },
                                    Inst::EnvGet { dst, depth, slot } => {
                                        i = Inst::EnvGet { dst: bbase + *dst, depth: depth - 1, slot: *slot }
                                    }
                                    Inst::EnvSet { depth, slot, src } => {
                                        i = Inst::EnvSet { depth: depth - 1, slot: *slot, src: bbase + *src }
                                    }
                                    _ => i.map_regs(&mut |r| bbase + r),
                                }
                                insts.push(i);
                            }
                            let mut t = cb.term.clone();
                            match t {
                                Term::Return(r) => {
                                    // `next` / end of block: back to the yield
                                    insts.push(Inst::Move { dst: ydst, src: bbase + r });
                                    insts.push(Inst::FrameSet { slot: inner_fr });
                                    t = Term::Jump(BlockId(yc as u32));
                                }
                                Term::Throw { kind: ThrowKind::Break, val } => {
                                    // `break v`: leaves the inlined call with v
                                    insts.push(Inst::Move { dst, src: bbase + val });
                                    insts.push(Inst::FrameSet { slot: fr });
                                    t = Term::Jump(j);
                                }
                                _ => t.map(&mut |r| bbase + r, &mut |b| BlockId(b.0 + bb0)),
                            }
                            grown += insts.len() + 1;
                            blocks.push(Block { insts, term: t, handler: None });
                            depth.push(dp + 2);
                            hot.push(hb);
                            chain.push(bchain.clone());
                            frame.push(Some(bslot));
                        }
                    }
                }
            }
        }
        bi += 1;
    }
    *budget = budget.saturating_sub(grown);
    p.funcs[fi].blocks = blocks;
    p.funcs[fi].nregs = nregs;
}

/// Registers of `f` (beyond the parameters) that may be read before any
/// write on some path: an inlined copy must reset them to nil (the
/// function's own prologue nil-fills every register).
pub fn maybe_undef(f: &Function) -> Vec<Reg> {
    let n = f.nregs as usize;
    let nb = f.blocks.len();
    // defined-on-entry sets, None = not reached yet (top)
    let mut ins: Vec<Option<Vec<bool>>> = vec![None; nb];
    let mut e = vec![false; n];
    for r in 0..(f.params.slot_count() as usize).min(n) {
        e[r] = true;
    }
    ins[0] = Some(e);
    let mut need = vec![false; n];
    let mut changed = true;
    while changed {
        changed = false;
        for b in 0..nb {
            let Some(mut d) = ins[b].clone() else { continue };
            for i in &f.blocks[b].insts {
                let mut u = vec![];
                crate::types::uses(i, &mut u);
                for r in u {
                    if (r as usize) < n && !d[r as usize] {
                        need[r as usize] = true;
                    }
                }
                if let Ok(Some(x)) = crate::dst_of(i) {
                    if (x as usize) < n {
                        d[x as usize] = true;
                    }
                }
            }
            let mut u = vec![];
            crate::types::term_uses(&f.blocks[b].term, &mut u);
            for r in u {
                if (r as usize) < n && !d[r as usize] {
                    need[r as usize] = true;
                }
            }
            let mut succ = vec![];
            match &f.blocks[b].term {
                Term::Jump(t) => succ.push(t.0 as usize),
                Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => {
                    succ.push(then.0 as usize);
                    succ.push(els.0 as usize)
                }
                _ => {}
            }
            for s in succ {
                let nd = match &ins[s] {
                    None => d.clone(),
                    Some(o) => o.iter().zip(&d).map(|(a, b)| *a && *b).collect(),
                };
                if ins[s].as_ref() != Some(&nd) {
                    ins[s] = Some(nd);
                    changed = true;
                }
            }
        }
    }
    (0..n as u32).filter(|&r| need[r as usize] && r >= f.params.slot_count()).collect()
}

/// `r` was last set by an Integer/Float literal in `before` (`i + 1`).
fn numeric_literal(before: &[Inst], r: Option<Reg>) -> bool {
    let Some(r) = r else { return false };
    for i in before.iter().rev() {
        if let Ok(Some(d)) = crate::dst_of(i) {
            if d == r {
                return matches!(i, Inst::Int(..) | Inst::Float(..));
            }
        }
    }
    false
}

/// Receiver of an operator probably holds a number: last set (through
/// moves) in `before` by a captured local, a literal or another operator.
fn numeric_ish(p: &Program, before: &[Inst], mut r: Reg) -> bool {
    for i in before.iter().rev() {
        match i {
            Inst::Move { dst, src } if *dst == r => r = *src,
            _ => {
                if let Ok(Some(d)) = crate::dst_of(i) {
                    if d == r {
                        return match i {
                            Inst::EnvGet { .. } | Inst::Int(..) | Inst::Float(..) => true,
                            Inst::Send { name, .. } => {
                                let n = &p.symbols[name.0 as usize];
                                is_operator(n) || matches!(n.as_str(), "size" | "length" | "count" | "to_i" | "to_f")
                            }
                            _ => false,
                        };
                    }
                }
            }
        }
    }
    false
}
