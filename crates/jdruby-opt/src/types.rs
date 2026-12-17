//! Typed-speculation analysis (first stage of the MIR).
//!
//! The back end emits every function twice inside one LLVM function:
//!
//! * the *generic* version: the HIR as before (every value boxed, every
//!   operator guarded by tag tests);
//! * *specialised* versions of each block, keyed by the types of the
//!   registers live at block entry (block versioning, at most
//!   [`MAX_VERSIONS`] per block). In them, a register known to hold a Float
//!   lives as a raw `double`, a known Fixnum skips its tag test, and an
//!   operator whose operand types are unknown *speculates* the type this
//!   analysis hints at. A failed speculation (wrong tag, redefined operator,
//!   integer overflow) boxes the live raw doubles and continues in the
//!   generic version right before the failing instruction, so a wrong guess
//!   costs one tag test plus a jump and the rest of that invocation runs
//!   exactly the old code.
//!
//! This module computes what the emitter needs: register uses, liveness at
//! block entry, and per-register type hints. Hints are flow-insensitive and
//! only steer speculation; correctness never depends on them.

use jdruby_ir::{Function, Inst, Program, Reg, Term};

/// Static type of a register in a specialised version.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Ty {
    Unknown,
    Fixnum,
    Float,
}

/// Maximum specialised versions per HIR block.
pub const MAX_VERSIONS: usize = 2;

pub struct FnInfo {
    /// `live_in[b][r]`: register `r` may be read before written from the
    /// start of block `b`.
    pub live_in: Vec<Vec<bool>>,
    /// `live_at[b][i]`: registers live just before instruction `i` of `b`.
    pub live_at: Vec<Vec<Vec<Reg>>>,
    /// `live_term[b]`: registers live just before the terminator of `b`
    /// (handler live-ins included).
    pub live_term: Vec<Vec<Reg>>,
    /// Speculation hint per register.
    pub hint: Vec<Ty>,
    /// Blocks on a CFG cycle: specialised versions exist only for these;
    /// generic code enters them on loop entry edges.
    pub in_loop: Vec<bool>,
    /// Whether specialisation can pay off (arithmetic and a loop).
    pub worth: bool,
}

/// Arithmetic/comparison operator names the emitter specialises.
pub fn num_op(name: &str) -> Option<(bool, bool)> {
    // (is_arith, float_ok)
    Some(match name {
        "+" | "-" | "*" => (true, true),
        "/" => (true, true),
        "%" => (true, false),
        "<" | "<=" | ">" | ">=" => (false, true),
        _ => return None,
    })
}

/// Registers read by `i`.
pub fn uses(i: &Inst, out: &mut Vec<Reg>) {
    let mut all = Vec::new();
    jdruby_ir::verify::inst_regs(i, &mut all);
    match crate::dst_of(i) {
        Ok(Some(d)) if all.first() == Some(&d) => out.extend(&all[1..]),
        _ => out.extend(all),
    }
}

pub(crate) fn term_uses(t: &Term, out: &mut Vec<Reg>) {
    match t {
        Term::Branch { cond, .. } => out.push(*cond),
        Term::BranchUndef { reg, .. } => out.push(*reg),
        Term::Return(r) | Term::Raise(r) => out.push(*r),
        Term::Throw { val, .. } => out.push(*val),
        _ => {}
    }
}

fn succs(t: &Term) -> Vec<usize> {
    match t {
        Term::Jump(b) => vec![b.0 as usize],
        Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => {
            vec![then.0 as usize, els.0 as usize]
        }
        _ => vec![],
    }
}

/// Functions too large for the per-instruction analyses (quadratic in
/// registers x instructions): generated tables such as a 230k-element array
/// literal. They get no inlining, scalar replacement, typed versions or
/// deopt; `analyze` returns empty liveness for them.
pub fn huge(f: &Function) -> bool {
    let insts: usize = f.blocks.iter().map(|b| b.insts.len() + 1).sum();
    insts > 50_000 || (f.nregs as usize).saturating_mul(f.blocks.len()) > 20_000_000
}

pub fn analyze(p: &Program, f: &Function) -> FnInfo {
    let n = f.nregs as usize;
    let nb = f.blocks.len();
    if huge(f) {
        return FnInfo {
            live_in: vec![vec![]; nb],
            live_at: f.blocks.iter().map(|b| vec![vec![]; b.insts.len()]).collect(),
            live_term: vec![vec![]; nb],
            hint: vec![Ty::Unknown; n],
            worth: false,
            in_loop: vec![false; nb],
        };
    }
    // zsuper reads the parameter registers implicitly
    let nparams = f.params.slot_count() as usize;
    // ---- liveness ----
    let mut gen = vec![vec![false; n]; nb];
    let mut kill = vec![vec![false; n]; nb];
    let mut u = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for i in &b.insts {
            u.clear();
            uses(i, &mut u);
            if let Inst::Super { zsuper: true, .. } = i {
                u.extend(0..nparams.min(n) as Reg);
            }
            for &r in &u {
                let r = r as usize;
                if r < n && !kill[bi][r] {
                    gen[bi][r] = true;
                }
            }
            match crate::dst_of(i) {
                Ok(Some(d)) if (d as usize) < n => kill[bi][d as usize] = true,
                _ => {}
            }
        }
        u.clear();
        term_uses(&b.term, &mut u);
        for &r in &u {
            let r = r as usize;
            if r < n && !kill[bi][r] {
                gen[bi][r] = true;
            }
        }
    }
    let mut live_in = gen.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for bi in (0..nb).rev() {
            let b = &f.blocks[bi];
            let mut out = vec![false; n];
            let mut ss = succs(&b.term);
            if let Some(h) = b.handler {
                ss.push(h.0 as usize);
            }
            for s in ss {
                if s < nb {
                    for r in 0..n {
                        out[r] |= live_in[s][r];
                    }
                }
            }
            for r in 0..n {
                let v = gen[bi][r] || (out[r] && !kill[bi][r]);
                if v && !live_in[bi][r] {
                    live_in[bi][r] = true;
                    changed = true;
                }
            }
        }
    }
    // ---- liveness before each instruction ----
    let mut live_at = Vec::with_capacity(nb);
    let mut live_term: Vec<Vec<Reg>> = Vec::with_capacity(nb);
    for (bi, b) in f.blocks.iter().enumerate() {
        let mut cur = vec![false; n];
        for s in succs(&b.term) {
            if s < nb {
                for r in 0..n {
                    cur[r] |= live_in[s][r];
                }
            }
        }
        if let Some(h) = b.handler {
            for r in 0..n {
                cur[r] |= live_in[h.0 as usize][r];
            }
        }
        u.clear();
        term_uses(&b.term, &mut u);
        for &r in &u {
            if (r as usize) < n {
                cur[r as usize] = true;
            }
        }
        live_term.push((0..n as Reg).filter(|&r| cur[r as usize]).collect());
        let mut per = vec![vec![]; b.insts.len()];
        for (ii, i) in b.insts.iter().enumerate().rev() {
            if let Ok(Some(d)) = crate::dst_of(i) {
                if (d as usize) < n {
                    cur[d as usize] = false;
                }
            }
            u.clear();
            uses(i, &mut u);
            if let Inst::Super { zsuper: true, .. } = i {
                u.extend(0..nparams.min(n) as Reg);
            }
            for &r in &u {
                if (r as usize) < n {
                    cur[r as usize] = true;
                }
            }
            // handler may observe anything live at its entry
            if let Some(h) = b.handler {
                for r in 0..n {
                    cur[r] |= live_in[h.0 as usize][r];
                }
            }
            per[ii] = (0..n as Reg).filter(|&r| cur[r as usize]).collect();
        }
        let _ = bi;
        live_at.push(per);
    }
    // ---- hints ----
    let mut hint = vec![Ty::Unknown; n];
    let mut worth = false;
    // declared parameter types (`#:` signatures, cg19): the entry check
    // emitted by the lowering ran before the body, so these are good guesses
    if let Some(a) = p.annot_of(f) {
        for (i, &(t, nilable)) in a.params.iter().enumerate() {
            if i < n && !nilable {
                match t {
                    jdruby_ir::DeclTy::Integer => hint[i] = Ty::Fixnum,
                    jdruby_ir::DeclTy::Float => hint[i] = Ty::Float,
                    _ => {}
                }
            }
        }
    }
    let up = |h: &mut Vec<Ty>, r: Reg, t: Ty| -> bool {
        let r = r as usize;
        if r < h.len() && h[r] < t {
            h[r] = t;
            true
        } else {
            false
        }
    };
    let mut changed = true;
    let mut rounds = 0;
    while changed && rounds < 20 {
        changed = false;
        rounds += 1;
        for b in &f.blocks {
            for i in &b.insts {
                match i {
                    Inst::Float(d, _) => changed |= up(&mut hint, *d, Ty::Float),
                    Inst::Int(d, v) if jdruby_abi_fixable(*v) => changed |= up(&mut hint, *d, Ty::Fixnum),
                    Inst::Move { dst, src } => {
                        let t = hint[*src as usize].max(hint[*dst as usize]);
                        changed |= up(&mut hint, *dst, t);
                        changed |= up(&mut hint, *src, t);
                    }
                    Inst::Send { dst, recv, name, args, blk: None, flags } if args.len() == 1 && !flags.splat => {
                        let nm = p.symbols[name.0 as usize].as_str();
                        if let Some((arith, _)) = num_op(nm) {
                            worth = true;
                            let (a, bb) = (*recv, args[0]);
                            let ta = hint[a as usize];
                            let tb = hint[bb as usize];
                            let td = if arith { hint[*dst as usize] } else { Ty::Unknown };
                            if ta == Ty::Float || tb == Ty::Float || td == Ty::Float {
                                if arith {
                                    changed |= up(&mut hint, *dst, Ty::Float);
                                }
                                for r in [a, bb] {
                                    if hint[r as usize] == Ty::Unknown {
                                        changed |= up(&mut hint, r, Ty::Float);
                                    }
                                }
                            } else if ta == Ty::Fixnum || tb == Ty::Fixnum {
                                for r in [a, bb] {
                                    changed |= up(&mut hint, r, Ty::Fixnum);
                                }
                                if arith && nm != "/" {
                                    changed |= up(&mut hint, *dst, Ty::Fixnum);
                                }
                            }
                        } else if nm == "sqrt" && is_math(p, f, *recv) {
                            worth = true;
                            changed |= up(&mut hint, *dst, Ty::Float);
                            changed |= up(&mut hint, args[0], Ty::Float);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // ---- blocks on a cycle (only those get specialised versions) ----
    let mut in_loop = vec![false; nb];
    for b0 in 0..nb {
        // b0 is on a cycle iff b0 is reachable from one of its successors
        let mut seen = vec![false; nb];
        let mut st: Vec<usize> = succs(&f.blocks[b0].term).into_iter().filter(|&x| x < nb).collect();
        while let Some(x) = st.pop() {
            if x == b0 {
                in_loop[b0] = true;
                break;
            }
            if !seen[x] {
                seen[x] = true;
                st.extend(succs(&f.blocks[x].term).into_iter().filter(|&y| y < nb));
            }
        }
    }
    // cg21 (off with JDRUBY_ANNOT_SPEC=0): a loop-free method with checked
    // Integer/Float parameters gets typed versions of its body too
    if worth && annot_spec() && p.annot_of(f).is_some_and(|a| a.params.iter().any(|&(t, n)| !n && matches!(t, jdruby_ir::DeclTy::Integer | jdruby_ir::DeclTy::Float))) {
        for b in 1..nb {
            if !matches!(f.blocks[b].term, Term::Raise(_)) {
                in_loop[b] = true;
            }
        }
    }
    let worth = worth && in_loop.iter().any(|&x| x);
    FnInfo { live_in, live_at, live_term, hint, worth, in_loop }
}

fn annot_spec() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_ANNOT_SPEC").as_deref() != Ok("0"))
}

fn jdruby_abi_fixable(v: i64) -> bool {
    (-(1i64 << 62)..(1i64 << 62)).contains(&v)
}

/// True when every definition of `r` in `f` is `ConstGet Math` (lexical or
/// top-level): candidate for the inlined `Math.sqrt`.
pub fn is_math(p: &Program, f: &Function, r: Reg) -> bool {
    let mut any = false;
    for b in &f.blocks {
        for i in &b.insts {
            if let Ok(Some(d)) = crate::dst_of(i) {
                if d == r {
                    match i {
                        Inst::ConstGet { name, base, .. }
                            if p.symbols[name.0 as usize] == "Math"
                                && matches!(base, jdruby_ir::ConstBase::Lexical | jdruby_ir::ConstBase::Top) =>
                        {
                            any = true
                        }
                        _ => return false,
                    }
                }
            }
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;
    use jdruby_ir::*;

    fn send(dst: Reg, recv: Reg, name: u32, arg: Reg) -> Inst {
        Inst::Send { dst, recv, name: SymId(name), args: vec![arg], blk: None, flags: CallFlags::default() }
    }

    /// r0 = param; loop { r1 = r0 * 0.5 (float literal r2); r3 = i + 1 }
    fn prog() -> Program {
        let mut p = Program::default();
        p.symbols = vec!["*".into(), "+".into(), "<".into()];
        let f = Function {
            name: "f".into(),
            kind: FuncKind::Method,
            line: 1,
            parent: None,
            params: Params { req: 2, ..Default::default() }.into(),
            nregs: 6,
            env_slots: vec![],
            full_env: false,
            catches_return: false,
            blocks: vec![
                Block { insts: vec![Inst::Int(4, 0)], term: Term::Jump(BlockId(1)), handler: None },
                Block {
                    insts: vec![send(5, 4, 2, 1)],
                    term: Term::Branch { cond: 5, then: BlockId(2), els: BlockId(3) },
                    handler: None,
                },
                Block {
                    insts: vec![Inst::Float(2, 0.5), send(3, 0, 0, 2), Inst::Int(5, 1), send(4, 4, 1, 5)],
                    term: Term::Jump(BlockId(1)),
                    handler: None,
                },
                Block { insts: vec![], term: Term::Return(3), handler: None },
            ],
        };
        p.funcs.push(f);
        p
    }

    #[test]
    fn hints_liveness_loops() {
        let p = prog();
        let i = analyze(&p, &p.funcs[0]);
        assert!(i.worth);
        assert_eq!(i.hint[0], Ty::Float, "operand of x * 0.5 is hinted Float");
        assert_eq!(i.hint[3], Ty::Float);
        assert_eq!(i.hint[4], Ty::Fixnum, "loop counter");
        assert_eq!(i.in_loop, vec![false, true, true, false]);
        // r3 is returned after the loop, so it is live at the loop header;
        // r2 (the literal) is not.
        assert!(i.live_in[1][3] && i.live_in[1][4] && i.live_in[1][1] && !i.live_in[1][2]);
        assert_eq!(i.live_at[2][1], vec![0, 1, 2, 4]);
    }

    #[test]
    fn no_loop_not_worth() {
        let mut p = prog();
        p.funcs[0].blocks[2].term = Term::Jump(BlockId(3));
        let i = analyze(&p, &p.funcs[0]);
        assert!(!i.worth);
    }

    #[test]
    fn math_receiver() {
        let mut p = prog();
        p.symbols.push("Math".into());
        p.funcs[0].blocks[0].insts.push(Inst::ConstGet { dst: 5, base: ConstBase::Lexical, name: SymId(3) });
        assert!(!is_math(&p, &p.funcs[0], 5), "r5 also defined by other instructions");
        p.funcs[0].blocks[0].insts.push(Inst::ConstGet { dst: 0, base: ConstBase::Lexical, name: SymId(3) });
        // only a hint (the inlined call is guarded by the CallCache identity)
        assert!(is_math(&p, &p.funcs[0], 0));
    }
}
