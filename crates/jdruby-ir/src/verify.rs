//! Structural checks on a `Program`: every block is terminated, all block /
//! function / symbol / string ids and registers are in range, handlers point
//! at existing blocks, and closure references point at block/lambda
//! functions whose `parent` is the referencing function.

use crate::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    pub func: u32,
    pub block: Option<u32>,
    pub msg: String,
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.block {
            Some(b) => write!(f, "fn{} bb{}: {}", self.func, b, self.msg),
            None => write!(f, "fn{}: {}", self.func, self.msg),
        }
    }
}

/// Every register an instruction reads or writes.
pub fn inst_regs(i: &Inst, out: &mut Vec<Reg>) {
    use Inst::*;
    let cb = |b: &ConstBase, out: &mut Vec<Reg>| {
        if let ConstBase::Scoped(r) = b {
            out.push(*r)
        }
    };
    let bk = |b: &Option<BlockArg>, out: &mut Vec<Reg>| {
        if let Some(BlockArg::Pass(r)) = b {
            out.push(*r)
        }
    };
    match i {
        Nil(d) | True(d) | False(d) | SelfVal(d) | Int(d, _) | BigInt(d, _) | Float(d, _) | Sym(d, _) => out.push(*d),
        Str { dst, .. } => out.push(*dst),
        Move { dst, src } | Splat { dst, src } | StrToSym { dst, src } | Not { dst, src } | IsNil { dst, src } | IsType { dst, src, .. } => {
            out.extend([*dst, *src])
        }
        Regexp { dst, src, .. } => out.extend([*dst, *src]),
        RegexpOnceEnter { dst, .. } => out.push(*dst),
        RegexpOnceFinish { state, src, .. } => {
            out.push(*state);
            out.extend(src);
        }
        EnvGet { dst, .. } | IvarGet { dst, .. } | GvarGet { dst, .. } | CvarGet { dst, .. } | SpecialGet { dst, .. } => {
            out.push(*dst)
        }
        EnvSet { src, .. } | IvarSet { src, .. } | GvarSet { src, .. } | CvarSet { src, .. } | SpecialSet { src, .. } => {
            out.push(*src)
        }
        ConstGet { dst, base, .. } => {
            out.push(*dst);
            cb(base, out)
        }
        ConstSet { base, src, .. } => {
            out.push(*src);
            cb(base, out)
        }
        Send { dst, recv, args, blk, .. } => {
            out.extend([*dst, *recv]);
            out.extend(args);
            bk(blk, out)
        }
        Super { dst, args, blk, .. } => {
            out.push(*dst);
            out.extend(args);
            bk(blk, out)
        }
        Yield { dst, args, .. } => {
            out.push(*dst);
            out.extend(args)
        }
        MakeProc { dst, .. } | BlockProc(dst) | ExcTake(dst) | PendingSave(dst) | CatchBreak(dst) => out.push(*dst),
        Array { dst, elems } => {
            out.push(*dst);
            out.extend(elems)
        }
        ArrayPush { ary, src } | ArrayConcat { ary, src } => out.extend([*ary, *src]),
        Hash { dst, pairs } => {
            out.push(*dst);
            out.extend(pairs)
        }
        HashMerge { hash, src } => out.extend([*hash, *src]),
        Range { dst, lo, hi, .. } => out.extend([*dst, *lo, *hi]),
        StrConcat { dst, parts } => {
            out.push(*dst);
            out.extend(parts)
        }
        DefMethod { dst, .. } => out.push(*dst),
        // cg26: the scoped base is an operand too (`module A::B`)
        DefModule { dst, base, .. } => {
            out.push(*dst);
            cb(base, out);
        }
        DefSingletonMethod { dst, recv, .. } => out.extend([*dst, *recv]),
        DefClass { dst, base, superclass, .. } => {
            out.push(*dst);
            cb(base, out);
            out.extend(superclass)
        }
        SingletonClass { dst, obj, .. } => out.extend([*dst, *obj]),
        Alias { .. } | GvarAlias { .. } | Line(_) | Position(_) | Poll => {}
        AliasDyn { new, old } => out.extend([*new, *old]),
        Undef { name } => out.push(*name),
        ExcMatch { dst, exc, matcher } => out.extend([*dst, *exc, *matcher]),
        ErrinfoSet { src } => out.push(*src),
        InlineCheck { dst, recv, .. } => out.extend([*dst, *recv]),
        NewCheck { dst, cls, .. } | NewObj { dst, cls } => out.extend([*dst, *cls]),
        IvarGetOf { dst, obj, .. } => out.extend([*dst, *obj]),
        IvarSetOf { obj, src, .. } => out.extend([*obj, *src]),
        FramePush { recv, data, .. } => out.extend([*recv, *data]),
        FrameSet { .. } => {}
        PendingRestore { saved } => out.push(*saved),
        Defined { dst, what } => {
            out.push(*dst);
            match what {
                DefinedKind::Const(b, _) => cb(b, out),
                DefinedKind::Method(Some(r), _) => out.push(*r),
                _ => {}
            }
        }
    }
}

pub fn verify(p: &Program) -> Result<(), Vec<VerifyError>> {
    let mut errs = vec![];
    let nf = p.funcs.len() as u32;
    if let Some(e) = p.entry {
        if e.0 >= nf {
            errs.push(VerifyError { func: e.0, block: None, msg: "entry out of range".into() });
        }
    }
    for (fi, f) in p.funcs.iter().enumerate() {
        let fi = fi as u32;
        let mut err = |b: Option<usize>, m: String| errs.push(VerifyError { func: fi, block: b.map(|x| x as u32), msg: m });
        if f.blocks.is_empty() {
            err(None, "no blocks".into());
            continue;
        }
        if let Some(par) = f.parent {
            if par.0 >= nf {
                err(None, "parent out of range".into());
            }
        }
        if f.params.slot_count() > f.nregs {
            err(None, "nregs smaller than parameter slots".into());
        }
        let nb = f.blocks.len() as u32;
        let mut rs = vec![];
        for (bi, b) in f.blocks.iter().enumerate() {
            if let Some(h) = b.handler {
                if h.0 >= nb {
                    err(Some(bi), format!("handler bb{} out of range", h.0));
                } else if h.0 as usize == bi {
                    err(Some(bi), "block is its own handler".into());
                } else if !matches!(
                    f.blocks[h.0 as usize].insts.first(),
                    Some(Inst::ExcTake(_) | Inst::PendingSave(_) | Inst::CatchBreak(_))
                ) {
                    err(Some(bi), format!("handler bb{} does not start with ExcTake/PendingSave/CatchBreak", h.0));
                }
            }
            for inst in &b.insts {
                rs.clear();
                inst_regs(inst, &mut rs);
                for r in &rs {
                    if *r >= f.nregs {
                        err(Some(bi), format!("register %{} out of range (nregs={})", r, f.nregs));
                    }
                }
                let mut syms: Vec<SymId> = vec![];
                let mut fns: Vec<(FuncId, bool)> = vec![];
                match inst {
                    Inst::Sym(_, s) | Inst::IvarGet { name: s, .. } | Inst::IvarSet { name: s, .. } => syms.push(*s),
                    Inst::GvarGet { name: s, .. } | Inst::GvarSet { name: s, .. } => syms.push(*s),
                    Inst::CvarGet { name: s, .. } | Inst::CvarSet { name: s, .. } => syms.push(*s),
                    Inst::ConstGet { name: s, .. } => syms.push(*s),
                    Inst::ConstSet { name: s, base, .. } => {
                        syms.push(*s);
                        if *base == ConstBase::Top {
                            err(Some(bi), "ConstSet with Top base".into());
                        }
                    }
                    Inst::Send { name, blk, .. } => {
                        syms.push(*name);
                        if let Some(BlockArg::Literal(fid)) = blk {
                            fns.push((*fid, true));
                        }
                    }
                    Inst::Super { blk: Some(BlockArg::Literal(fid)), .. } => fns.push((*fid, true)),
                    Inst::MakeProc { func, .. } => fns.push((*func, true)),
                    Inst::DefMethod { name, func, .. } | Inst::DefSingletonMethod { name, func, .. } => {
                        syms.push(*name);
                        fns.push((*func, false))
                    }
                    Inst::DefClass { name, body, .. } | Inst::DefModule { name, body, .. } => {
                        syms.push(*name);
                        fns.push((*body, false));
                        if p.funcs.get(body.0 as usize).is_some_and(|f| f.kind != FuncKind::ClassBody || f.is_singleton_class_body()) {
                            err(Some(bi), format!("fn{} is not a class or module body", body.0));
                        }
                    }
                    Inst::SingletonClass { body, .. } => {
                        fns.push((*body, false));
                        if p.funcs.get(body.0 as usize).is_some_and(|f| !f.is_singleton_class_body()) {
                            err(Some(bi), format!("fn{} is not a singleton class body", body.0));
                        }
                    }
                    Inst::Alias { new, old } | Inst::GvarAlias { new, old } => syms.extend([*new, *old]),
                    Inst::EnvGet { depth, slot, .. } | Inst::EnvSet { depth, slot, .. } => {
                        // Walk `depth` lexical parents and check the slot exists.
                        let mut g = Some(FuncId(fi));
                        for _ in 0..*depth {
                            g = g.and_then(|x| p.funcs.get(x.0 as usize)).and_then(|x| x.parent);
                        }
                        match g.and_then(|x| p.funcs.get(x.0 as usize)) {
                            None => err(Some(bi), format!("env depth {} has no function", depth)),
                            Some(owner) => {
                                if *slot as usize >= owner.env_slots.len() {
                                    err(Some(bi), format!("env slot {} out of range at depth {}", slot, depth));
                                }
                            }
                        }
                    }
                    _ => {}
                }
                if let Inst::Str { s, .. } | Inst::BigInt(_, s) = inst {
                    if s.0 as usize >= p.strings.len() {
                        err(Some(bi), "string id out of range".into());
                    }
                }
                for s in syms {
                    if s.0 as usize >= p.symbols.len() {
                        err(Some(bi), "symbol id out of range".into());
                    }
                }
                for (fid, closure) in fns {
                    match p.funcs.get(fid.0 as usize) {
                        None => err(Some(bi), format!("fn{} out of range", fid.0)),
                        Some(g) => {
                            if closure && !matches!(g.kind, FuncKind::Block | FuncKind::Lambda) {
                                err(Some(bi), format!("fn{} used as closure but is {:?}", fid.0, g.kind));
                            }
                            if closure && g.parent != Some(FuncId(fi)) {
                                err(Some(bi), format!("closure fn{} has a different parent", fid.0));
                            }
                        }
                    }
                }
            }
            let tgt = |t: &BlockId| t.0 < nb;
            let ok = match &b.term {
                Term::Unset => {
                    err(Some(bi), "missing terminator".into());
                    true
                }
                Term::Jump(t) => tgt(t),
                Term::Branch { cond, then, els } | Term::BranchUndef { reg: cond, then, els } => {
                    if *cond >= f.nregs {
                        err(Some(bi), format!("register %{} out of range", cond));
                    }
                    tgt(then) && tgt(els)
                }
                Term::Return(r) | Term::Raise(r) | Term::Throw { val: r, .. } => {
                    if *r >= f.nregs {
                        err(Some(bi), format!("register %{} out of range", r));
                    }
                    true
                }
                Term::Propagate => true,
            };
            if !ok {
                err(Some(bi), "jump target out of range".into());
            }
            if let Term::Throw { kind, .. } = b.term {
                // The optimizer can drop an unreachable SingletonClass instruction
                // while leaving its function in the program.
                let singleton_return = kind == ThrowKind::Return && f.is_singleton_class_body() && f.parent.is_some();
                if !matches!(f.kind, FuncKind::Block | FuncKind::Lambda | FuncKind::Eval) && !singleton_return {
                    err(Some(bi), "throw outside a block function".into());
                }
            }
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_missing_terminator_and_bad_reg() {
        let mut p = Program::default();
        p.funcs.push(Function {
            name: "<main>".into(),
            kind: FuncKind::Top,
            line: 1,
            parent: None,
            params: Default::default(),
            nregs: 1,
            env_slots: vec![],
            full_env: false,
            catches_return: false,
            blocks: vec![Block { insts: vec![Inst::Nil(3)], term: Term::Unset, handler: None }],
        });
        let e = verify(&p).unwrap_err();
        assert_eq!(e.len(), 2);
        p.funcs[0].blocks[0] = Block { insts: vec![Inst::Nil(0)], term: Term::Return(0), handler: None };
        assert!(verify(&p).is_ok());
        assert!(crate::print::print_program(&p).contains("ret %0"));
    }
}
