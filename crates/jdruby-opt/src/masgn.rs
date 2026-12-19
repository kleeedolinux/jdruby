//! Parallel assignment: the front end lowers every `a, b = x, y` through
//! `Array.try_convert([x, y])` and `[]` reads. When the right-hand side is a
//! fresh Array literal, Ruby never calls `try_convert` (the literal is
//! spread directly), so this pass rewrites the pattern into register moves
//! and drops the Array when the masgn value is unused.
//!
//! Pattern (block B, then B1/B2 joining at B3):
//! ```text
//! B:  %a = [e0, e1, ...]; %c = const ::Array; %t = send %c.try_convert(%a)
//!     br %t, B1, B2
//! B1: %x = %t ; jump B3        B2: %x = [%a] ; jump B3
//! B3: ... %k = i ; %d = send %x.[](%k) ...
//! ```

use crate::dst_of;
use jdruby_ir::{ConstBase, Function, Inst, Program, Reg, SymId, Term};

pub struct Syms {
    array: SymId,
    try_convert: SymId,
    aref: SymId,
}

impl Syms {
    pub fn find(p: &Program) -> Option<Syms> {
        let f = |n: &str| p.symbols.iter().position(|s| s == n).map(|i| SymId(i as u32));
        Some(Syms { array: f("Array")?, try_convert: f("try_convert")?, aref: f("[]")? })
    }
}

/// Conservative "may read register `r`" over the Debug text of an
/// instruction: numbers inside `SymId(..)`/`StrId(..)`/`FuncId(..)`/
/// `BlockId(..)` are not registers; constant-only instructions read nothing.
fn mentions(s: &str, r: Reg) -> bool {
    for p in ["Int(", "Line(", "Position(", "Float(", "BigInt(", "Nil(", "True(", "False(", "Sym(", "Str {", "Poll"] {
        if s.starts_with(p) {
            return false;
        }
    }
    let mut t = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = ["SymId(", "StrId(", "FuncId(", "BlockId("].iter().filter_map(|k| rest.find(k).map(|i| (i, k.len()))).min() {
        t.push_str(&rest[..i.0]);
        let after = &rest[i.0 + i.1..];
        rest = after.find(')').map(|j| &after[j + 1..]).unwrap_or("");
    }
    t.push_str(rest);
    let r = r.to_string();
    t.split(|c: char| !c.is_ascii_digit()).any(|t| t == r)
}

fn preds(f: &Function, target: usize) -> usize {
    f.blocks
        .iter()
        .filter(|b| {
            let t = match b.term {
                Term::Jump(t) => t.0 as usize == target,
                Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => {
                    then.0 as usize == target || els.0 as usize == target
                }
                _ => false,
            };
            t || b.handler.map(|h| h.0 as usize == target).unwrap_or(false)
        })
        .count()
}

pub fn parallel_assign(f: &mut Function, s: &Syms) {
    for b in 0..f.blocks.len() {
        rewrite(f, b, s);
    }
}

fn rewrite(f: &mut Function, b: usize, s: &Syms) -> Option<()> {
    let blk = &f.blocks[b];
    let n = blk.insts.len();
    if n < 3 {
        return None;
    }
    let (a, elems) = match &blk.insts[n - 3] {
        Inst::Array { dst, elems } => (*dst, elems.clone()),
        _ => return None,
    };
    let c = match &blk.insts[n - 2] {
        Inst::ConstGet { dst, base: ConstBase::Top, name } if *name == s.array => *dst,
        _ => return None,
    };
    let t = match &blk.insts[n - 1] {
        Inst::Send { dst, recv, name, args, blk: None, .. } if *recv == c && *name == s.try_convert && args[..] == [a] => {
            *dst
        }
        _ => return None,
    };
    let (b1, b2) = match blk.term {
        Term::Branch { cond, then, els } if cond == t => (then.0 as usize, els.0 as usize),
        _ => return None,
    };
    let x = match (&f.blocks[b1].insts[..], &f.blocks[b1].term) {
        ([Inst::Move { dst, src }], Term::Jump(_)) if *src == t => *dst,
        _ => return None,
    };
    let b3 = match &f.blocks[b1].term {
        Term::Jump(j) => *j,
        _ => return None,
    };
    match (&f.blocks[b2].insts[..], &f.blocks[b2].term) {
        ([Inst::Array { dst, elems }], Term::Jump(j)) if *dst == x && elems[..] == [a] && *j == b3 => {}
        _ => return None,
    }
    if preds(f, b1) != 1 || preds(f, b2) != 1 || elems.contains(&x) || elems.contains(&a) {
        return None;
    }

    // B: drop the conversion, x = a, jump straight to B3.
    let bb = &mut f.blocks[b];
    bb.insts.truncate(n - 2);
    bb.insts.push(Inst::Move { dst: x, src: a });
    bb.term = Term::Jump(b3);

    // B3: element reads become moves while nothing clobbers the sources.
    let b3u = b3.0 as usize;
    if preds(f, b3u) <= 3 {
        let mut consts: Vec<(Reg, i64)> = vec![];
        let insts = &mut f.blocks[b3u].insts;
        for i in insts.iter_mut() {
            if let Inst::Send { dst, recv, name, args, blk: None, flags } = i {
                if *recv == x && *name == s.aref && args.len() == 1 && !flags.splat && !flags.kwargs {
                    if let Some(&(_, k)) = consts.iter().find(|(r, _)| *r == args[0]) {
                        let d = *dst;
                        *i = if k >= 0 && (k as usize) < elems.len() {
                            Inst::Move { dst: d, src: elems[k as usize] }
                        } else if k < 0 && ((-k) as usize) <= elems.len() {
                            Inst::Move { dst: d, src: elems[(elems.len() as i64 + k) as usize] }
                        } else {
                            Inst::Nil(d)
                        };
                    }
                }
            }
            if let Inst::Int(r, k) = i {
                let (r, k) = (*r, *k);
                consts.retain(|(q, _)| *q != r);
                consts.push((r, k));
                continue;
            }
            match dst_of(i) {
                Err(()) => break,
                Ok(Some(d)) => {
                    consts.retain(|(q, _)| *q != d);
                    if d == x || d == a || elems.contains(&d) {
                        break;
                    }
                }
                Ok(None) => {}
            }
        }
    }

    // Drop the Array when neither `a` nor `x` is read anywhere else.
    let used = f.blocks.iter().enumerate().any(|(bi, blk)| {
        if bi == b1 || bi == b2 {
            return false;
        }
        let ti = format!("{:?}", blk.term);
        (mentions(&ti, a) || mentions(&ti, x))
            || blk.insts.iter().enumerate().any(|(ii, inst)| {
                let skip = bi == b && (ii == n - 3 || ii == n - 2);
                if skip {
                    return false;
                }
                let d = format!("{inst:?}");
                mentions(&d, a) || mentions(&d, x)
            })
    });
    if !used {
        let bb = &mut f.blocks[b];
        bb.insts.truncate(n - 3);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jdruby_ir::*;

    #[test]
    fn rewrites_swap() {
        let mut p = Program::default();
        let arr = p.sym("Array");
        let tc = p.sym("try_convert");
        let aref = p.sym("[]");
        let ivx = p.sym("@a");
        let blk = |insts, term| Block { insts, term, handler: None };
        let f = Function {
            name: "f".into(),
            kind: FuncKind::Method,
            line: 1,
            parent: None,
            params: Params { req: 2, ..Default::default() }.into(),
            nregs: 12,
            env_slots: vec![],
            full_env: false,
            catches_return: false,
            blocks: vec![
                blk(
                    vec![
                        Inst::Move { dst: 2, src: 0 },
                        Inst::Move { dst: 3, src: 1 },
                        Inst::Array { dst: 4, elems: vec![2, 3] },
                        Inst::ConstGet { dst: 5, base: ConstBase::Top, name: arr },
                        Inst::Send { dst: 6, recv: 5, name: tc, args: vec![4], blk: None, flags: CallFlags::default() },
                    ],
                    Term::Branch { cond: 6, then: BlockId(1), els: BlockId(2) },
                ),
                blk(vec![Inst::Move { dst: 7, src: 6 }], Term::Jump(BlockId(3))),
                blk(vec![Inst::Array { dst: 7, elems: vec![4] }], Term::Jump(BlockId(3))),
                blk(
                    vec![
                        Inst::Int(8, 0),
                        Inst::Send { dst: 9, recv: 7, name: aref, args: vec![8], blk: None, flags: CallFlags::default() },
                        Inst::IvarSet { name: ivx, src: 9 },
                        Inst::Int(10, 1),
                        Inst::Send { dst: 11, recv: 7, name: aref, args: vec![10], blk: None, flags: CallFlags::default() },
                    ],
                    Term::Return(11),
                ),
            ],
        };
        p.funcs.push(f);
        optimize(&mut p, 2);
        let f = &p.funcs[0];
        assert_eq!(f.blocks.len(), 2, "{:?}", f.blocks);
        assert!(!f.blocks[0].insts.iter().any(|i| matches!(i, Inst::Array { .. } | Inst::Send { .. })), "{:?}", f.blocks[0]);
        assert!(matches!(f.blocks[1].insts[1], Inst::Move { dst: 9, src: 2 }));
        assert!(matches!(f.blocks[1].insts[4], Inst::Move { dst: 11, src: 3 }));
    }

    use crate::optimize;
}
