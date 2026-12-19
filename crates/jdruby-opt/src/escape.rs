//! Escape analysis, first stage: array literals that never escape.
//!
//! An `Array { dst, elems }` whose register is read exactly once in the whole
//! function, by an immediately following `dst.size` / `dst.length` /
//! `dst.empty?` (no arguments, no block; only `Line` markers in between) is
//! *sinkable*: the back end does not allocate it. The call is answered from
//! the literal's element count when the call cache shows the builtin method
//! of Array (identity guard: builtin kind, owner Array, original name); on
//! any other outcome the array is materialised at that point (elements are
//! still in their registers: nothing in between can write them) and the call
//! is sent normally, so redefining `Array#size` keeps working.
//!
//! Negative cases (not sunk): the register is read anywhere else (stored in
//! an ivar, passed to a call, returned, captured by a block through an env
//! slot - env slots are not registers, so a literal assigned to a captured
//! local is an `EnvSet` use), assigned twice, or the reading call is not the
//! next instruction (an exception or `binding` in between could observe it).

use jdruby_ir::{Function, Inst, Program, Reg};
use std::collections::HashSet;

/// `(block, inst)` positions of sinkable `Array` instructions.
pub fn sinkable_arrays(p: &Program, f: &Function) -> HashSet<(usize, usize)> {
    let mut out = HashSet::new();
    if std::env::var_os("JDRUBY_NOSINK").is_some() {
        return out;
    }
    let n = f.nregs as usize;
    let mut uses = vec![0u32; n];
    let mut defs = vec![0u32; n];
    let mut buf = Vec::new();
    for b in &f.blocks {
        for i in &b.insts {
            buf.clear();
            crate::types::uses(i, &mut buf);
            for r in &buf {
                if let Some(u) = uses.get_mut(*r as usize) {
                    *u += 1;
                }
            }
            match crate::dst_of(i) {
                Ok(Some(d)) => {
                    if let Some(x) = defs.get_mut(d as usize) {
                        *x += 1;
                    }
                }
                Ok(None) => {}
                Err(()) => return out,
            }
        }
        buf.clear();
        crate::types::term_uses(&b.term, &mut buf);
        for r in &buf {
            if let Some(u) = uses.get_mut(*r as usize) {
                *u += 1;
            }
        }
    }
    let once = |r: Reg| uses.get(r as usize) == Some(&1) && defs.get(r as usize) == Some(&1);
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, i) in b.insts.iter().enumerate() {
            let Inst::Array { dst, elems } = i else { continue };
            if !once(*dst) || elems.contains(dst) {
                continue;
            }
            let next = b.insts[ii + 1..].iter().find(|x| !matches!(x, Inst::Line(_) | Inst::Position(_)));
            if let Some(Inst::Send { recv, name, args, blk: None, dst: d2, .. }) = next {
                let nm = p.symbols[name.0 as usize].as_str();
                if recv == dst && args.is_empty() && d2 != dst && matches!(nm, "size" | "length" | "empty?") {
                    out.insert((bi, ii));
                }
            }
        }
    }
    out
}
