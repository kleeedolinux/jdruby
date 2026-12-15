//! Env demotion (cg13): env slots that no closure body references live in
//! registers.
//!
//! Lowering puts every local of a scope that creates a block or lambda in
//! the heap env (jdruby-lower `scope.rs` `all_locals`) so `Proc#binding`
//! sees locals the block does not mention (`eval(expr, blk.binding)` in
//! Rails' `assert_difference`). Such a "binding-only" slot is observable
//! only through a binding of a closure created by this function.
//!
//! cg14: demotion applies only to functions whose every closure is a
//! literal block (without nested closures) passed to a core iterator name
//! (`NO_SPILL`): the builtins never take the binding nor keep the block, so
//! no binding can be observed after or outside that call. Any other closure
//! (`proc {}`/`lambda`/`->`, a block to another method or `super`) may
//! escape and have its binding read or written at any later time (also
//! after the function returned), so such functions keep every local in the
//! env. A user definition of a core iterator name (`def each`, which
//! `assume::method_added` notices after boot) breaks the premise: each
//! `NO_SPILL` site is guarded by the intrinsic `__jd_core_iter_ok` (one load
//! of the `REDEF_CORE_ITER` bit in compiled code) and spills before /
//! reloads after the call when the bit is set; once it is set, new compiles
//! do not demote at all (`REDEFINED` probe). Scalar replacement treats the
//! spill path as an exit (sroa.rs), so objects stay virtual on the fast
//! path. Residual: a frame that was already running demoted code when the
//! name got redefined, and whose block the user method stores, sees later
//! reads of that block's binding as of the call.
//!
//! Not applied to `full_env` functions, evals, on-stack-replacement
//! compiles (the interpreter's env holds the values at entry) or with
//! `JDRUBY_DEOPT=1` (deopt resumes in the interpreter, which reads the
//! env). `JDRUBY_ENV_DEMOTE=0` disables.

use jdruby_ir::{BlockArg, FuncKind, Inst, Program};

fn enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("JDRUBY_ENV_DEMOTE").as_deref() != Ok("0") && std::env::var("JDRUBY_DEOPT").as_deref() != Ok("1")
    })
}

/// Core iteration methods whose builtin versions never take the binding of
/// their block: a literal block passed to them needs no spill (a spill is a
/// use that keeps scalar replacement from removing an object live across
/// the loop, e.g. bench/micro/alloc.rb). Gap: a user redefinition of one of
/// these names that reads `blk.binding` sees binding-only locals as nil /
/// stale. `JDRUBY_ENV_DEMOTE_SPILL_ALL=1` spills at every closure site.
pub const NO_SPILL: &[&str] = &[
    "times", "each", "each_with_index", "each_with_object", "each_index", "each_char", "each_byte", "each_line",
    "each_key", "each_value", "each_pair", "each_slice", "each_cons", "map", "map!", "collect", "flat_map",
    "select", "select!", "filter", "filter_map", "reject", "reject!", "upto", "downto", "step", "loop", "inject",
    "reduce", "sum", "count", "any?", "all?", "none?", "find", "detect", "find_index", "index", "sort_by", "min_by",
    "max_by", "group_by", "partition", "tap", "then", "delete_if", "keep_if", "fill", "sort", "sort!", "zip",
    "uniq", "tally_by", "take_while", "drop_while", "sum", "gsub", "sub", "scan",
];

fn spill_all() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("JDRUBY_ENV_DEMOTE_SPILL_ALL").as_deref() == Ok("1"))
}

/// Name of the guard intrinsic (compiled as a test of `REDEF_CORE_ITER`;
/// sroa.rs treats its false successor as an exit).
pub const ITER_OK: &str = "__jd_core_iter_ok";

/// Probe "a core iterator name has a user definition" (the CLI installs
/// `jdruby_runtime::assume::core_iter_redefined`).
pub static REDEFINED: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// A closure that may outlive the instruction creating it, or whose
/// binding a builtin might take: its function keeps every local in the env.
fn escaping_closure(syms: &[String], nested: &[bool], i: &Inst) -> bool {
    match i {
        Inst::Send { blk: Some(BlockArg::Literal(bf)), name, .. } => {
            spill_all() || nested[bf.0 as usize] || !NO_SPILL.contains(&syms[name.0 as usize].as_str())
        }
        Inst::Super { blk: Some(BlockArg::Literal(_)), .. } | Inst::MakeProc { .. } => true,
        _ => false,
    }
}

fn core_iter_site(i: &Inst) -> bool {
    matches!(i, Inst::Send { blk: Some(BlockArg::Literal(_)), .. })
}

/// Demotes binding-only env slots of every function of `p`.
pub fn demote_all(p: &mut Program) {
    if !enabled() || REDEFINED.get().is_some_and(|f| f()) {
        return;
    }
    // slots accessed at depth >= 1 by any function, per ancestor function
    // (conservative: a slot index touched at any depth >= 1 by a descendant
    // counts for every ancestor)
    let n = p.funcs.len();
    let mut used: Vec<Vec<bool>> = p.funcs.iter().map(|f| vec![false; f.env_slots.len()]).collect();
    // functions containing another function (a nested block may take a
    // binding that sees our locals even under a NO_SPILL method)
    let mut nested = vec![false; n];
    for g in &p.funcs {
        if let Some(a) = g.parent {
            nested[a.0 as usize] = true;
        }
    }
    for g in 0..n {
        let mut slots = vec![];
        for b in &p.funcs[g].blocks {
            for i in &b.insts {
                if let Inst::EnvGet { depth, slot, .. } | Inst::EnvSet { depth, slot, .. } = i {
                    if *depth >= 1 {
                        slots.push(*slot as usize);
                    }
                }
            }
        }
        if slots.is_empty() {
            continue;
        }
        let mut cur = p.funcs[g].parent;
        let mut guard = 0;
        while let Some(a) = cur {
            let a = a.0 as usize;
            for &s in &slots {
                if let Some(x) = used[a].get_mut(s) {
                    *x = true;
                }
            }
            cur = p.funcs[a].parent;
            guard += 1;
            if guard > n {
                break;
            }
        }
    }
    for fi in 0..n {
        let f = &p.funcs[fi];
        if f.full_env || matches!(f.kind, FuncKind::Eval) || f.env_slots.is_empty() || f.blocks.is_empty() || targets_entry(f) {
            continue;
        }
        if f.blocks.iter().any(|b| b.insts.iter().any(|i| escaping_closure(&p.symbols, &nested, i))) {
            continue;
        }
        let demote: Vec<u32> = (0..f.env_slots.len() as u32).filter(|&s| !used[fi][s as usize]).collect();
        if std::env::var_os("JDRUBY_ENV_DEMOTE_DEBUG").is_some() {
            eprintln!("envdemote f{fi} {}: slots {:?} demote {:?}", f.name, f.env_slots, demote);
        }
        if demote.is_empty() {
            continue;
        }
        let ok = p.sym(ITER_OK);
        demote_fn(&mut p.funcs[fi], &demote, ok);
    }
}

/// Some edge (or handler) goes back to block 0: the entry loads would rerun.
fn targets_entry(f: &jdruby_ir::Function) -> bool {
    f.blocks.iter().any(|b| {
        let mut hit = b.handler.is_some_and(|h| h.0 == 0);
        b.term.clone().map(&mut |r| r, &mut |t| {
            hit |= t.0 == 0;
            t
        });
        hit
    })
}

/// Rewrites env accesses of `demote` to registers; each core-iterator site
/// becomes (`t` = guard result)
/// `B: ..; t = __jd_core_iter_ok; branch t -> SEND, SPILL`,
/// `SPILL: env <- regs; jump SEND`, `SEND: site; branch t -> JOIN, RELOAD`,
/// `RELOAD: regs <- env; jump JOIN`, `JOIN: rest of B`.
fn demote_fn(f: &mut jdruby_ir::Function, demote: &[u32], ok: jdruby_ir::SymId) {
    use jdruby_ir::{Block, BlockId, CallFlags, Term};
    let mut reg_of = vec![u32::MAX; f.env_slots.len()];
    for &s in demote {
        reg_of[s as usize] = f.nregs;
        f.nregs += 1;
    }
    let spill: Vec<Inst> = demote.iter().map(|&s| Inst::EnvSet { depth: 0, slot: s, src: reg_of[s as usize] }).collect();
    let reload: Vec<Inst> = demote.iter().map(|&s| Inst::EnvGet { dst: reg_of[s as usize], depth: 0, slot: s }).collect();
    let mut bi = 0;
    // SPILL/SEND/RELOAD blocks made here (their env accesses are real)
    let mut sends = std::collections::HashSet::new();
    while bi < f.blocks.len() {
        if sends.contains(&bi) {
            bi += 1;
            continue;
        }
        let old = std::mem::take(&mut f.blocks[bi].insts);
        let mut out = Vec::with_capacity(old.len());
        let mut it = old.into_iter();
        let mut split = None;
        while let Some(i) = it.next() {
            match i {
                Inst::EnvGet { dst, depth: 0, slot } if reg_of[slot as usize] != u32::MAX => {
                    out.push(Inst::Move { dst, src: reg_of[slot as usize] })
                }
                Inst::EnvSet { depth: 0, slot, src } if reg_of[slot as usize] != u32::MAX => {
                    out.push(Inst::Move { dst: reg_of[slot as usize], src })
                }
                i if core_iter_site(&i) => {
                    split = Some((i, it.collect::<Vec<_>>()));
                    break;
                }
                i => out.push(i),
            }
        }
        if let Some((site, rest)) = split {
            let h = f.blocks[bi].handler;
            let term = std::mem::take(&mut f.blocks[bi].term);
            let t = f.nregs;
            let me = f.nregs + 1;
            f.nregs += 2;
            let n = f.blocks.len() as u32;
            let (bspill, bsend, breload, bjoin) = (BlockId(n), BlockId(n + 1), BlockId(n + 2), BlockId(n + 3));
            sends.extend([n as usize, n as usize + 1, n as usize + 2]);
            out.push(Inst::SelfVal(me));
            out.push(Inst::Send {
                dst: t,
                recv: me,
                name: ok,
                args: vec![],
                blk: None,
                flags: CallFlags { fcall: true, ..Default::default() },
            });
            f.blocks[bi].insts = out;
            f.blocks[bi].term = Term::Branch { cond: t, then: bsend, els: bspill };
            f.blocks.push(Block { insts: spill.clone(), term: Term::Jump(bsend), handler: h });
            f.blocks.push(Block { insts: vec![site], term: Term::Branch { cond: t, then: bjoin, els: breload }, handler: h });
            f.blocks.push(Block { insts: reload.clone(), term: Term::Jump(bjoin), handler: h });
            f.blocks.push(Block { insts: rest, term, handler: h });
        } else {
            f.blocks[bi].insts = out;
        }
        bi += 1;
    }
    // a fresh local is nil (a constant keeps the inliner's type hints exact;
    // parameters are copied in by the prologue below)
    let mut entry: Vec<Inst> = demote.iter().map(|&s| Inst::Nil(reg_of[s as usize])).collect();
    entry.append(&mut f.blocks[0].insts);
    f.blocks[0].insts = entry;
}
