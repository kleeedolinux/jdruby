//! IR optimisation passes. Deliberately small: LLVM does the heavy lifting
//! after codegen; passes here only do what is cheaper or only possible on the
//! Ruby-level IR.
//!
//! `types` is the first stage of the typed mid-level IR: instead of a
//! separate SSA data structure, the back end (jdruby-codegen `emit.rs`)
//! emits typed *block versions* of loop blocks keyed by which registers hold
//! raw doubles, speculates operand types from the hints computed here, and
//! side-exits to the generic code on a failed guard. Design notes:
//!
//! * Why versions inside one LLVM function and not a profile-driven second
//!   tier: MCJIT cannot replace a function in place, and a second module per
//!   hot function needs every module global (symbols, caches, metas) to be
//!   shared across modules. Static speculation is safe because a wrong guess
//!   only costs a jump to the old code; the remaining cost is compile time
//!   (the specialised copy roughly doubles a loop's IR), which is why only
//!   blocks on a cycle get versions and run-once code is `optnone`.
//! * Redefinition: specialised operators still test the redefinition flags
//!   word (one load LLVM hoists between calls); a redefinition in the middle
//!   of a hot loop makes the next guard fail and the loop continues in the
//!   generic code (tests/lang/12_metaprogramming/cg_redefine_hot.rb).

//!
//! Compile-time / tiering notes (cg3, measured on the box):
//! * Per-module fixed cost is ~2.4 ms (init + MCJIT finalisation); a small
//!   method costs ~8 ms of LLVM at the O1 pipeline + SelectionDAG and ~1.5 ms
//!   with `optnone` (FastISel). `jdruby -v` alone is ~11 ms (process start:
//!   libLLVM.so load, relocations, static constructors), so `-e 1` (~19 ms)
//!   is mostly not compile time.
//! * The CLI generates the main module's machine code on a helper thread
//!   while the runtime boots (crates/jdruby/src/main.rs, `Jit::prepare_at` +
//!   `Prepared::finish`); boot is only ~2 ms, so this saves little today.
//! * A profile-driven second tier (counter at entry/back-edge, recompile the
//!   hot function in a new module, repoint method entries) is NOT built yet:
//!   on the measured losers the hot function is compiled once either way
//!   (fib: the whole run is one method) so a baseline tier would add, not
//!   save, compile time; it pays off for programs with much cold code.
//!   Needed pieces: cross-module references to metas/caches (non-internal
//!   linkage with the module prefix), and a runtime entry that replaces
//!   `RMe.func` for every entry whose `meta` matches and bumps the method
//!   serial (owned by the runtime).
//! * Unrolled self-recursion (opt-in `JDRUBY_SELFINLINE=1`; costs more
//!   compile time than it saves on the benches until a hot tier exists): small methods that call themselves by name
//!   (fcall) get an always-inline copy (codegen `self_inline_clone`); the
//!   call cache must still resolve to the method's own function, so
//!   redefinition and overrides behave as before
//!   (tests/lang/12_metaprogramming/cg3_self_recursion.rb).
//! * `escape` (stage 1): array literals only read by `.size`/`.length`/
//!   `.empty?` are not allocated (materialised on the guard's slow path).
//! * `inline` (cg4): guarded inlining of methods / attr readers /
//!   `Class#new`+`initialize` / yielding methods with their literal block,
//!   resolved by unique name, checked at run time (`InlineCheck`,
//!   `NewCheck`; per-site cache on class + method serial), virtual frames
//!   keep backtraces identical. `JDRUBY_INLINE=0` disables,
//!   `JDRUBY_INLINE_GROWTH` caps added instructions per function.
//! * `sroa` (cg4, escape stage 2): non-escaping fresh objects become
//!   registers; a generic copy of the function behind deopt exits handles
//!   every guard miss (`JDRUBY_SROA=0` disables). Tests:
//!   tests/lang/{02_methods/cg4_inline,03_blocks_procs/cg4_inline_yield,
//!   04_classes_modules/cg4_sroa}.rb.

use jdruby_ir::{BlockId, Function, Inst, Program, Reg, Term};

pub mod envdemote;
pub mod escape;
pub mod inline;
pub mod sroa;
mod masgn;
pub mod types;

/// Runs the IR pipeline for `level` (0 = nothing).
pub fn optimize(p: &mut Program, level: u32) {
    if level == 0 {
        return;
    }
    let syms = masgn::Syms::find(p);
    for f in &mut p.funcs {
        if let Some(s) = &syms {
            masgn::parallel_assign(f, s);
        }
        prune_unreachable(f);
    }
    let defs = inline::Defs::find(p);
    // before inlining: the inliner's type hints see registers, not env loads
    envdemote::demote_all(p);
    inline::inline_calls(p, &defs);
    for f in &mut p.funcs {
        if fold_type_checks(f) {
            prune_unreachable(f);
        }
    }
    for fi in 0..p.funcs.len() {
        if !p.funcs[fi].blocks.iter().any(|b| b.insts.iter().any(|i| matches!(i, Inst::NewObj { .. }))) {
            continue;
        }
        dead_literals(&mut p.funcs[fi]);
        let mut f = std::mem::replace(&mut p.funcs[fi], empty_fn());
        sroa::scalar_replace(p, &mut f, None);
        p.funcs[fi] = f;
    }
}

/// Optimisation for an on-stack-replacement compile of function `fi`
/// (ADR-0002): only inlining into `fi`, which keeps every block index and
/// register of `fi` meaning what it meant (calls split a block at the call;
/// the prefix keeps the index, new blocks and registers are appended), so
/// the interpreter's registers can enter any block of the result. Other
/// functions are untouched.
pub fn optimize_osr(p: &mut Program, fi: usize, level: u32) {
    if level == 0 || matches!(p.funcs[fi].kind, jdruby_ir::FuncKind::Eval) || p.funcs[fi].full_env {
        return;
    }
    // loop headers of the original function: the interpreter enters there
    let entries: Vec<usize> = {
        let f = &p.funcs[fi];
        let mut v = vec![];
        for (bi, b) in f.blocks.iter().enumerate() {
            b.term.clone().map(&mut |r| r, &mut |t| {
                if (t.0 as usize) <= bi {
                    v.push(t.0 as usize);
                }
                t
            });
        }
        v.sort_unstable();
        v.dedup();
        v
    };
    let defs = inline::Defs::find(p);
    inline::inline_one(p, fi, &defs);
    // keeps block ids (the dead fail blocks stay, unreachable)
    fold_type_checks(&mut p.funcs[fi]);
    // scalar replacement of objects allocated after the loop entry (keeps
    // block ids and registers: the S version is the original numbering)
    if std::env::var("JDRUBY_OSR_SROA").as_deref() != Ok("0")
        && p.funcs[fi].blocks.iter().any(|b| b.insts.iter().any(|i| matches!(i, Inst::NewObj { .. })))
    {
        dead_literals(&mut p.funcs[fi]);
        let mut f = std::mem::replace(&mut p.funcs[fi], empty_fn());
        sroa::scalar_replace(p, &mut f, Some(&entries));
        p.funcs[fi] = f;
    }
}

/// Static `#:` type of register `r` in `blocks` when its only definition
/// (following moves) is a literal: `Int`/`BigInt` Integer, `Float`, `Str`,
/// `Array`, `Nil`. Parameters (`r < nparams`) have an implicit definition.
pub(crate) fn lit_ty(blocks: &[jdruby_ir::Block], nparams: usize, r: Reg) -> Option<jdruby_ir::DeclTy> {
    use jdruby_ir::DeclTy as D;
    let mut r = r;
    for _ in 0..8 {
        if (r as usize) < nparams {
            return None;
        }
        let mut def = None;
        let mut n = 0;
        for b in blocks {
            for i in &b.insts {
                if let Ok(Some(d)) = dst_of(i) {
                    if d == r {
                        n += 1;
                        def = Some(i);
                    }
                }
            }
        }
        if n != 1 {
            return None;
        }
        match def? {
            Inst::Int(..) | Inst::BigInt(..) => return Some(D::Integer),
            Inst::Float(..) => return Some(D::Float),
            Inst::Str { .. } => return Some(D::String),
            Inst::Array { .. } => return Some(D::Array),
            Inst::Nil(_) => return Some(D::Nil),
            Inst::Move { src, .. } => r = *src,
            _ => return None,
        }
    }
    None
}

/// `IsType` of a register whose type is a literal's (`lit_ty`), with the
/// block branching on it: the branch becomes a jump to the passing side
/// (the raising side becomes unreachable). Returns whether anything changed.
pub fn fold_type_checks(f: &mut Function) -> bool {
    let np = f.params.slot_count() as usize;
    let mut hits = vec![];
    for (bi, b) in f.blocks.iter().enumerate() {
        if let (Some(Inst::IsType { dst, src, ty }), Term::Branch { cond, then, .. }) = (b.insts.last(), &b.term) {
            if cond == dst && lit_ty(&f.blocks, np, *src) == Some(*ty) {
                hits.push((bi, *dst, *then));
            }
        }
    }
    for &(bi, dst, then) in &hits {
        let b = &mut f.blocks[bi];
        b.insts.pop();
        b.insts.push(Inst::True(dst));
        b.term = Term::Jump(then);
    }
    !hits.is_empty()
}

fn empty_fn() -> Function {
    Function {
        name: String::new(),
        kind: jdruby_ir::FuncKind::Method,
        line: 0,
        parent: None,
        params: Default::default(),
        nregs: 0,
        env_slots: vec![],
        full_env: false,
        catches_return: false,
        blocks: vec![],
    }
}

/// Drops array literals whose register is never read (e.g. the value of a
/// multiple assignment in an inlined `initialize`).
fn dead_literals(f: &mut Function) {
    let mut read = vec![false; f.nregs as usize];
    for b in &f.blocks {
        for i in &b.insts {
            let mut u = vec![];
            types::uses(i, &mut u);
            for r in u {
                if let Some(x) = read.get_mut(r as usize) {
                    *x = true;
                }
            }
        }
        let mut u = vec![];
        types::term_uses(&b.term, &mut u);
        for r in u {
            if let Some(x) = read.get_mut(r as usize) {
                *x = true;
            }
        }
    }
    for b in &mut f.blocks {
        b.insts.retain(|i| !matches!(i, Inst::Array { dst, .. } if !read[*dst as usize]));
    }
}

/// Register written by `i`. `Err(())` when unknown (treat as clobbering
/// anything).
pub fn dst_of(i: &Inst) -> Result<Option<Reg>, ()> {
    use Inst::*;
    Ok(match i {
        Nil(d) | True(d) | False(d) | SelfVal(d) | Int(d, _) | BigInt(d, _) | Float(d, _) | Sym(d, _) => Some(*d),
        Str { dst, .. } | Move { dst, .. } | EnvGet { dst, .. } | IvarGet { dst, .. } | GvarGet { dst, .. } => Some(*dst),
        CvarGet { dst, .. } | ConstGet { dst, .. } | SpecialGet { dst, .. } | Send { dst, .. } | Super { dst, .. } => {
            Some(*dst)
        }
        Yield { dst, .. } | MakeProc { dst, .. } | Array { dst, .. } | Splat { dst, .. } | Hash { dst, .. } => Some(*dst),
        Range { dst, .. } | StrConcat { dst, .. } | StrToSym { dst, .. } | Regexp { dst, .. } => Some(*dst),
        RegexpOnceEnter { dst, .. } => Some(*dst),
        RegexpOnceFinish { .. } => None,
        DefMethod { dst, .. } | DefSingletonMethod { dst, .. } | DefClass { dst, .. } | DefModule { dst, .. } => {
            Some(*dst)
        }
        SingletonClass { dst, .. } | ExcMatch { dst, .. } | Defined { dst, .. } | Not { dst, .. } => Some(*dst),
        IsNil { dst, .. } | IsType { dst, .. } => Some(*dst),
        InlineCheck { dst, .. } | NewCheck { dst, .. } | NewObj { dst, .. } | IvarGetOf { dst, .. } => Some(*dst),
        IvarSetOf { .. } | FramePush { .. } | FrameSet { .. } => None,
        BlockProc(d) | ExcTake(d) | PendingSave(d) | CatchBreak(d) => Some(*d),
        EnvSet { .. } | IvarSet { .. } | GvarSet { .. } | CvarSet { .. } | ConstSet { .. } | SpecialSet { .. } => None,
        ArrayPush { .. } | ArrayConcat { .. } | HashMerge { .. } | Alias { .. } | AliasDyn { .. } => None,
        GvarAlias { .. } | Undef { .. } | ErrinfoSet { .. } | PendingRestore { .. } | Line(_) | Position(_) | Poll => None,
        #[allow(unreachable_patterns)]
        _ => return Err(()),
    })
}

fn succs(f: &Function, b: usize) -> Vec<BlockId> {
    let blk = &f.blocks[b];
    let mut v = match blk.term {
        Term::Jump(t) => vec![t],
        Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => vec![then, els],
        _ => vec![],
    };
    if let Some(h) = blk.handler {
        v.push(h);
    }
    v
}

/// Removes blocks unreachable from block 0 and renumbers the rest.
pub fn prune_unreachable(f: &mut Function) {
    let n = f.blocks.len();
    if n == 0 {
        return;
    }
    let mut seen = vec![false; n];
    let mut stack = vec![0usize];
    seen[0] = true;
    while let Some(b) = stack.pop() {
        for s in succs(f, b) {
            let s = s.0 as usize;
            if s < n && !seen[s] {
                seen[s] = true;
                stack.push(s);
            }
        }
    }
    if seen.iter().all(|&x| x) {
        return;
    }
    let mut map = vec![u32::MAX; n];
    let mut k = 0;
    for i in 0..n {
        if seen[i] {
            map[i] = k;
            k += 1;
        }
    }
    let old = std::mem::take(&mut f.blocks);
    let m = |b: BlockId| BlockId(map[b.0 as usize]);
    for (i, mut blk) in old.into_iter().enumerate() {
        if !seen[i] {
            continue;
        }
        blk.handler = blk.handler.map(m);
        blk.term = match blk.term {
            Term::Jump(t) => Term::Jump(m(t)),
            Term::Branch { cond, then, els } => Term::Branch { cond, then: m(then), els: m(els) },
            Term::BranchUndef { reg, then, els } => Term::BranchUndef { reg, then: m(then), els: m(els) },
            t => t,
        };
        f.blocks.push(blk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jdruby_ir::*;

    #[test]
    fn prunes_dead_block() {
        let mut f = Function {
            name: "f".into(),
            kind: FuncKind::Method,
            line: 1,
            parent: None,
            params: Default::default(),
            nregs: 1,
            env_slots: vec![],
            full_env: false,
            catches_return: false,
            blocks: vec![
                Block { insts: vec![], term: Term::Jump(BlockId(2)), handler: None },
                Block { insts: vec![], term: Term::Return(0), handler: None },
                Block { insts: vec![Inst::Nil(0)], term: Term::Return(0), handler: None },
            ],
        };
        prune_unreachable(&mut f);
        assert_eq!(f.blocks.len(), 2);
        assert!(matches!(f.blocks[0].term, Term::Jump(BlockId(1))));
    }
}
