//! yj5: does the `&blk` parameter of a method escape? (stack procs,
//! jdruby-runtime call.rs `blk_ok`; meta flag `FUNC_BLK_NOESCAPE`.)
//!
//! The parameter does not escape when every use of its register (and of
//! registers it was moved into) is one of: `blk.call(...)` (receiver only),
//! `blk.nil?` / `!blk` / a truthiness branch / `Not` / `IsNil`, passing it on
//! as `&blk` to a call or `super` (the callee re-checks at its own
//! boundary), or a further `Move`. Anything else (stored in a variable a
//! closure captures, an ivar/global/constant, a collection, passed as a
//! plain argument, returned, raised, any other method called on it) is an
//! escape. Conservative: any other instruction writing one of those
//! registers also counts as an escape.

use crate::{BlockArg, FuncKind, Function, Inst, Program, Reg, Term};

/// The register `i` writes with a fresh value that is never the block
/// (common instructions only; `None` = unknown, its occurrences count as
/// uses). `Move` is not here: its source is checked separately.
fn dst_of(i: &Inst) -> Option<Reg> {
    use Inst::*;
    Some(match i {
        Nil(d) | True(d) | False(d) | SelfVal(d) | Int(d, _) | BigInt(d, _) | Float(d, _) | Sym(d, _) => *d,
        Str { dst, .. } | Array { dst, .. } | Hash { dst, .. } | StrConcat { dst, .. } | Range { dst, .. } => *dst,
        Send { dst, .. } | Super { dst, .. } | Yield { dst, .. } | Move { dst, .. } | Not { dst, .. } | IsNil { dst, .. } => *dst,
        EnvGet { dst, .. } | IvarGet { dst, .. } | GvarGet { dst, .. } | ConstGet { dst, .. } | MakeProc { dst, .. } => *dst,
        _ => return None,
    })
}

/// Whether method `f` (function `fi` of `p`) may bind a frame-allocated
/// block to its `&blk` parameter. False for functions without one.
pub fn blk_noescape(p: &Program, fi: usize, f: &Function) -> bool {
    let r = if f.params.block {
        why(p, fi, f)
    } else if f.full_env && matches!(f.kind, FuncKind::Method) {
        Err("full_env (no &blk)".into())
    } else {
        Err(String::new())
    };
    // JDRUBY_BLKESC_WHY=1: print why `&blk` methods are rejected
    static WHY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *WHY.get_or_init(|| std::env::var("JDRUBY_BLKESC_WHY").is_ok_and(|v| v == "1")) {
        if let Some(e) = r.as_ref().err().filter(|e| !e.is_empty()) {
            eprintln!("[blkesc] line {} {}: {}", f.line, f.name, e);
        }
    }
    r.is_ok()
}

/// yj6: the env slot named `n` (the `&blk` parameter, kept in the env only
/// for Proc#binding by lowering's lazy slot) is never read or written by
/// IR: not by `f` (depth 0) nor by any function nested in it (any depth,
/// conservative). The runtime then fills it (call.rs blk_env_fill).
fn lazy_slot_unused(p: &Program, fi: usize, f: &Function, n: &str) -> bool {
    let Some(k) = f.env_slots.iter().position(|e| e == n) else { return true };
    let k = k as u32;
    // only writes matter: reads (closures via lowering's LazyBlk path, or
    // inlined closures) see nil until the runtime fills the slot and then
    // fall back to the home block (`__jd_outer_blk`)
    let touches = |g: &Function, nested: bool| {
        g.blocks.iter().any(|b| {
            b.insts.iter().any(|i| match i {
                Inst::EnvSet { depth, slot, .. } => *slot == k && (if nested { *depth > 0 } else { *depth == 0 }),
                _ => false,
            })
        })
    };
    if touches(f, false) {
        return false;
    }
    for (gi, g) in p.funcs.iter().enumerate() {
        // nested in f: parent chain reaches fi
        let mut c = g.parent;
        let mut guard = 0;
        while let Some(pid) = c {
            if pid.0 as usize == fi {
                if touches(g, true) {
                    return false;
                }
                break;
            }
            c = p.funcs.get(pid.0 as usize).and_then(|x| x.parent);
            guard += 1;
            if guard > 10_000 || pid.0 as usize == gi {
                break;
            }
        }
    }
    true
}

/// yj6: FUNC_BLK_LAZY_ENV: the `&blk` parameter has an env slot that IR
/// never touches (lowering's lazy slot); the runtime fills it.
pub fn blk_lazy_env(p: &Program, fi: usize, f: &Function) -> bool {
    let pr = &f.params;
    if !pr.block || pr.forward_all || f.full_env || !matches!(f.kind, FuncKind::Method) {
        return false;
    }
    let slot = pr.slot_count() - 1;
    match pr.names.get(slot as usize) {
        Some(n) if !n.is_empty() && f.env_slots.iter().any(|e| e == n) => lazy_slot_unused(p, fi, f, n),
        _ => false,
    }
}

fn why(p: &Program, fi: usize, f: &Function) -> Result<(), String> {
    let pr = &f.params;
    // yj7: `...` forwards its hidden "&" slot as BlockArg::Pass (lowering
    // forwarding_arguments): the same rule as a named &blk applies (a `...`
    // inside a closure captures "&" in the env = escape below). The runtime
    // gates forward_all methods separately (JDRUBY_STACK_PROC_FWDALL=0).
    if f.full_env {
        return Err("full_env".into());
    }
    if !matches!(f.kind, FuncKind::Method) {
        return Err("not a method".into());
    }
    // a lazy stub's body is not the method's body
    if p.lazy_def(fi as u32).is_some() {
        return Err("lazy stub".into());
    }
    let slot = pr.slot_count() - 1;
    // captured by a closure: the parameter lives in the heap environment
    if let Some(n) = pr.names.get(slot as usize) {
        if !n.is_empty() && f.env_slots.iter().any(|e| e == n) && !lazy_slot_unused(p, fi, f, n) {
            return Err(format!("captured by a closure ({})", n));
        }
    }
    if slot >= f.nregs {
        return Err("slot >= nregs".into());
    }
    let mut set = vec![false; f.nregs as usize];
    set[slot as usize] = true;
    let ins = |s: &[bool], r: Reg| s.get(r as usize).copied().unwrap_or(false);
    // grow the set through moves until stable
    loop {
        let mut grew = false;
        for b in &f.blocks {
            for i in &b.insts {
                if let Inst::Move { dst, src } = i {
                    if ins(&set, *src) && !ins(&set, *dst) {
                        set[*dst as usize] = true;
                        grew = true;
                    }
                }
            }
        }
        if !grew {
            break;
        }
    }
    for b in &f.blocks {
        for i in &b.insts {
            // occurrences of set registers this instruction may have
            let mut total = 0u32;
            let mut ic = i.clone();
            ic.map_regs(&mut |r| {
                if ins(&set, r) {
                    total += 1;
                }
                r
            });
            // (map_regs skips DefModule's base)
            if let Inst::DefModule { base: crate::ConstBase::Scoped(r), .. } = i {
                total += ins(&set, *r) as u32;
            }
            if total == 0 {
                continue;
            }
            // overwriting a register of the set leaks nothing (later uses
            // of the register are still checked)
            let wr = dst_of(i).is_some_and(|d| ins(&set, d)) as u32;
            let ok = wr + match i {
                Inst::Move { src, .. } => ins(&set, *src) as u32,
                Inst::Not { src, .. } | Inst::IsNil { src, .. } => ins(&set, *src) as u32,
                Inst::Send { recv, name, args, blk, .. } => {
                    if args.iter().any(|a| ins(&set, *a)) {
                        0
                    } else {
                        let nm = p.symbols.get(name.0 as usize).map(|s| s.as_str()).unwrap_or("");
                        let mut k = 0;
                        if ins(&set, *recv) && (nm == "call" || ((nm == "nil?" || nm == "!") && args.is_empty() && blk.is_none())) {
                            k += 1;
                        }
                        if let Some(BlockArg::Pass(r)) = blk {
                            if ins(&set, *r) {
                                k += 1;
                            }
                        }
                        k
                    }
                }
                Inst::Super { args, blk, .. } => {
                    if args.iter().any(|a| ins(&set, *a)) {
                        0
                    } else {
                        match blk {
                            Some(BlockArg::Pass(r)) if ins(&set, *r) => 1,
                            _ => 0,
                        }
                    }
                }
                _ => 0,
            };
            if ok != total {
                return Err(format!("use {:?}", i).chars().take(160).collect());
            }
        }
        match &b.term {
            Term::Return(x) | Term::Raise(x) | Term::Throw { val: x, .. } if ins(&set, *x) => return Err("returned/raised".into()),
            Term::BranchUndef { reg, .. } if ins(&set, *reg) => return Err("BranchUndef".into()),
            _ => {}
        }
    }
    Ok(())
}
