//! Escape analysis + scalar replacement of fresh objects (cg4, stage 2 of
//! `escape`). Runs after `inline`.
//!
//! The function is split into two versions with the same registers:
//! * the generic version G (a copy of the inlined function, appended), and
//! * the fast version S (the original block ids): every inline-miss block
//!   (the plain `Send` behind a failed `InlineCheck`/`NewCheck`) becomes a
//!   deoptimisation exit that materialises the live virtual objects into
//!   their registers and jumps to the same block of G. S never runs a miss.
//!
//! In S, a register class (registers connected by `Move`) is scalar-replaced
//! when every definition is a `NewObj` or a move inside the class, every use
//! is an ivar read, a move, an inlining guard (resolved from the class), the
//! self of a virtual frame, a truthiness test, or sits in an exit; its
//! ivars are all set right after `NewObj` (inlined `initialize`) and never
//! again (so copies are safe), it is definitely assigned wherever it is used
//! and at most one register of the class is live at each exit. Fields then
//! live in registers: no allocation, no write barrier, nothing for the GC.
//! Any other use (passed to a call, stored in an ivar/global/array,
//! returned, captured, `equal?`/`object_id`/`frozen?`... which are calls)
//! keeps the class allocated.

use jdruby_ir::*;
use std::collections::HashMap;

fn find(uf: &mut Vec<u32>, x: u32) -> u32 {
    let mut r = x;
    while uf[r as usize] != r {
        r = uf[r as usize];
    }
    let mut y = x;
    while uf[y as usize] != r {
        let n = uf[y as usize];
        uf[y as usize] = r;
        y = n;
    }
    r
}

fn succs(t: &Term) -> Vec<usize> {
    match t {
        Term::Jump(b) => vec![b.0 as usize],
        Term::Branch { then, els, .. } | Term::BranchUndef { then, els, .. } => vec![then.0 as usize, els.0 as usize],
        _ => vec![],
    }
}

/// `osr`: an on-stack-replacement compile with these blocks as the places
/// where compiled code may be entered with the interpreter's registers (loop
/// headers). Every interpreter register holds a real object there, so a
/// class with a register live into such a block stays allocated; only
/// objects allocated after entry go virtual. Block ids are kept.
pub fn scalar_replace(p: &Program, f: &mut Function, osr: Option<&[usize]>) -> bool {
    let entries = osr.unwrap_or(&[]);
    if std::env::var("JDRUBY_SROA").as_deref() == Ok("0") || f.full_env || f.blocks.len() > 3000 || crate::types::huge(f) {
        return false;
    }
    let nb = f.blocks.len();
    let n = f.nregs as usize;
    // exits: miss blocks of inlining guards
    let mut exit = vec![false; nb];
    let mut any_new = false;
    for b in &f.blocks {
        // ... and the raising side of a `#:` entry check (cg21): an inlined
        // typed callee's fail path reads its self (`raise` is an fcall) and
        // would otherwise keep the receiver allocated
        if let (
            Some(Inst::InlineCheck { dst, .. } | Inst::NewCheck { dst, .. } | Inst::IsType { dst, .. }),
            Term::Branch { cond, els, .. },
        ) = (b.insts.last(), &b.term)
        {
            if dst == cond {
                exit[els.0 as usize] = true;
            }
        }
        any_new |= b.insts.iter().any(|i| matches!(i, Inst::NewObj { .. }));
    }
    // envdemote's core-iterator guard `t`: its spill and reload paths (the
    // false successors of the branches on `t`) are exits too
    let guards: std::collections::HashSet<Reg> = f
        .blocks
        .iter()
        .filter_map(|b| match b.insts.last() {
            Some(Inst::Send { dst, name, .. }) if p.symbols[name.0 as usize] == crate::envdemote::ITER_OK => Some(*dst),
            _ => None,
        })
        .collect();
    for b in &f.blocks {
        if let Term::Branch { cond, els, .. } = &b.term {
            if guards.contains(cond) {
                exit[els.0 as usize] = true;
            }
        }
    }
    if !any_new {
        return false;
    }
    // classes of registers connected by moves (outside exits)
    let mut uf: Vec<u32> = (0..n as u32).collect();
    for (bi, b) in f.blocks.iter().enumerate() {
        if exit[bi] {
            continue;
        }
        for i in &b.insts {
            if let Inst::Move { dst, src } = i {
                let (a, c) = (find(&mut uf, *dst), find(&mut uf, *src));
                uf[a as usize] = c;
            }
        }
    }
    let mut bad = vec![false; n];
    let mut has_new = vec![false; n];
    for r in 0..(f.params.slot_count() as usize).min(n) {
        let c = find(&mut uf, r as u32);
        bad[c as usize] = true;
    }
    let mut mark = |uf: &mut Vec<u32>, bad: &mut Vec<bool>, r: Reg| {
        let c = find(uf, r);
        bad[c as usize] = true;
    };
    for (bi, b) in f.blocks.iter().enumerate() {
        if exit[bi] {
            continue;
        }
        for i in &b.insts {
            match i {
                Inst::NewObj { dst, cls } => {
                    let c = find(&mut uf, *dst);
                    has_new[c as usize] = true;
                    mark(&mut uf, &mut bad, *cls);
                }
                // nil (local initialisation) = "not assigned" below
                Inst::Move { .. } | Inst::Nil(_) => {}
                Inst::IvarGetOf { dst, .. } => mark(&mut uf, &mut bad, *dst),
                Inst::IvarSetOf { src, .. } => mark(&mut uf, &mut bad, *src),
                Inst::InlineCheck { dst, .. } => mark(&mut uf, &mut bad, *dst),
                Inst::FramePush { data, .. } => mark(&mut uf, &mut bad, *data),
                other => {
                    // every register of any other instruction escapes
                    let mut rs = vec![];
                    jdruby_ir::verify::inst_regs(other, &mut rs);
                    for r in rs {
                        mark(&mut uf, &mut bad, r);
                    }
                }
            }
        }
        match &b.term {
            Term::Branch { .. } | Term::Jump(_) => {}
            t => {
                let mut rs = vec![];
                crate::types::term_uses(t, &mut rs);
                for r in rs {
                    mark(&mut uf, &mut bad, r);
                }
            }
        }
    }
    let cand = |uf: &mut Vec<u32>, bad: &Vec<bool>, r: Reg| -> Option<u32> {
        if r as usize >= n {
            return None;
        }
        let c = find(uf, r);
        (has_new[c as usize] && !bad[c as usize]).then_some(c)
    };
    // ctor fields: ivars set right after each NewObj, along the jump chain
    let mut fields: HashMap<u32, Vec<SymId>> = HashMap::new();
    let mut ctor_sets: std::collections::HashSet<(usize, usize)> = Default::default();
    for bi in 0..nb {
        if exit[bi] {
            continue;
        }
        for ii in 0..f.blocks[bi].insts.len() {
            let Inst::NewObj { dst, .. } = f.blocks[bi].insts[ii] else { continue };
            let Some(c) = cand(&mut uf, &bad, dst) else { continue };
            let mut names = vec![];
            let (mut b, mut k) = (bi, ii + 1);
            let mut steps = 0;
            'walk: loop {
                while k < f.blocks[b].insts.len() {
                    match &f.blocks[b].insts[k] {
                        Inst::IvarSetOf { obj, name, .. } if *obj == dst => {
                            if names.contains(name) {
                                break 'walk;
                            }
                            names.push(*name);
                            ctor_sets.insert((b, k));
                        }
                        Inst::Move { dst: d, .. } if *d == dst => break 'walk,
                        Inst::Move { .. } | Inst::Nil(_) | Inst::Int(..) | Inst::Float(..) | Inst::Sym(..) => {}
                        Inst::True(_) | Inst::False(_) | Inst::Line(_) | Inst::Position(_) => {}
                        Inst::Array { .. } => {}
                        _ => break 'walk,
                    }
                    k += 1;
                }
                match f.blocks[b].term {
                    Term::Jump(t) if !exit[t.0 as usize] && steps < 8 => {
                        b = t.0 as usize;
                        k = 0;
                        steps += 1;
                    }
                    _ => break,
                }
            }
            match fields.get(&c) {
                Some(v) if *v != names => {
                    bad[c as usize] = true;
                }
                _ => {
                    fields.insert(c, names);
                }
            }
        }
    }
    // other ivar stores into a candidate: reject (objects are immutable
    // once built, so register copies never diverge)
    for (bi, b) in f.blocks.iter().enumerate() {
        if exit[bi] {
            continue;
        }
        for (ii, i) in b.insts.iter().enumerate() {
            if let Inst::IvarSetOf { obj, .. } = i {
                if !ctor_sets.contains(&(bi, ii)) {
                    mark(&mut uf, &mut bad, *obj);
                }
            }
        }
    }
    // definitely-assigned analysis for candidate registers (S version)
    let info = crate::types::analyze(p, f);
    for &e in entries {
        if e < nb {
            for r in 0..n as u32 {
                if info.live_in[e][r as usize] {
                    mark(&mut uf, &mut bad, r);
                }
            }
        }
    }
    let mut defd: Vec<Option<Vec<bool>>> = vec![None; nb];
    defd[0] = Some(vec![false; n]);
    let mut changed = true;
    let mut iters = 0;
    while changed && iters < 50 {
        changed = false;
        iters += 1;
        for b in 0..nb {
            if exit[b] {
                continue;
            }
            let Some(mut d) = defd[b].clone() else { continue };
            for i in &f.blocks[b].insts {
                assign(&mut d, i);
            }
            for s in succs(&f.blocks[b].term) {
                let nd = match &defd[s] {
                    None => d.clone(),
                    Some(o) => o.iter().zip(&d).map(|(a, b)| *a && *b).collect(),
                };
                if defd[s].as_ref() != Some(&nd) {
                    defd[s] = Some(nd);
                    changed = true;
                }
            }
        }
    }
    // must-equal partitions of registers (copies of one value): rep per reg
    let mut eq_in: Vec<Option<Vec<u32>>> = vec![None; nb];
    eq_in[0] = Some((0..n as u32).collect());
    let mut changed = true;
    let mut iters = 0;
    while changed && iters < 50 {
        changed = false;
        iters += 1;
        for b in 0..nb {
            if exit[b] {
                continue;
            }
            let Some(mut e) = eq_in[b].clone() else { continue };
            for i in &f.blocks[b].insts {
                let Ok(Some(x)) = crate::dst_of(i) else { continue };
                if x as usize >= n {
                    continue;
                }
                // x leaves its group
                let x = x as usize;
                if e[x] == x as u32 {
                    let mut nr = None;
                    for y in 0..n {
                        if y != x && e[y] == x as u32 {
                            let r = *nr.get_or_insert(y as u32);
                            e[y] = r;
                        }
                    }
                }
                e[x] = x as u32;
                if let Inst::Move { src, .. } = i {
                    if (*src as usize) < n && *src as usize != x {
                        e[x] = e[*src as usize];
                    }
                }
            }
            for s in succs(&f.blocks[b].term) {
                let ne = match &eq_in[s] {
                    None => e.clone(),
                    Some(o) => {
                        // meet: x ~ y iff equal in both; rep = first member
                        let mut first: HashMap<(u32, u32), u32> = HashMap::new();
                        (0..n).map(|x| *first.entry((o[x], e[x])).or_insert(x as u32)).collect()
                    }
                };
                if eq_in[s].as_ref() != Some(&ne) {
                    eq_in[s] = Some(ne);
                    changed = true;
                }
            }
        }
    }
    // uses must be definitely assigned; at most one object per class live
    // at each exit
    for bi in 0..nb {
        let Some(d0) = defd[bi].clone() else { continue };
        if exit[bi] {
            // live registers of a class must all be copies of one object
            let eq = eq_in[bi].as_ref().unwrap();
            let mut per: HashMap<u32, u32> = HashMap::new();
            for r in 0..n as u32 {
                if info.live_in[bi][r as usize] {
                    if let Some(c) = cand(&mut uf, &bad, r) {
                        if !d0[r as usize] {
                            bad[c as usize] = true;
                        }
                        let e = *per.entry(c).or_insert(eq[r as usize]);
                        if e != eq[r as usize] {
                            bad[c as usize] = true;
                        }
                    }
                }
            }
            continue;
        }
        let mut d = d0;
        for i in &f.blocks[bi].insts {
            let mut u = vec![];
            if matches!(i, Inst::Move { .. }) {
                assign(&mut d, i);
                continue;
            }
            crate::types::uses(i, &mut u);
            for r in u {
                if let Some(c) = cand(&mut uf, &bad, r) {
                    if !d[r as usize] {
                        bad[c as usize] = true;
                    }
                }
            }
            assign(&mut d, i);
        }
        if let Term::Branch { cond, .. } = f.blocks[bi].term {
            if let Some(c) = cand(&mut uf, &bad, cond) {
                if !d[cond as usize] {
                    bad[c as usize] = true;
                }
            }
        }
    }
    // registers to replace
    let mut repl: Vec<Option<(Reg, Vec<(SymId, Reg)>)>> = vec![None; n];
    let mut nregs = f.nregs;
    let mut any = false;
    for r in 0..n as u32 {
        if let Some(c) = cand(&mut uf, &bad, r) {
            let Some(names) = fields.get(&c) else { continue };
            let cls = nregs;
            nregs += 1;
            let fl = names.iter().map(|s| {
                nregs += 1;
                (*s, nregs - 1)
            });
            repl[r as usize] = Some((cls, fl.collect()));
            any = true;
        }
    }
    if !any {
        return false;
    }
    // G: the generic copy, appended
    let off = nb as u32;
    let mut g: Vec<Block> = f
        .blocks
        .iter()
        .map(|b| {
            let mut t = b.term.clone();
            t.map(&mut |r| r, &mut |x| BlockId(x.0 + off));
            Block { insts: b.insts.clone(), term: t, handler: b.handler.map(|h| BlockId(h.0 + off)) }
        })
        .collect();
    let tru = nregs;
    let nil = nregs + 1;
    nregs += 2;
    for bi in 0..nb {
        if exit[bi] {
            let mut insts = vec![];
            let mut done: HashMap<u32, Reg> = HashMap::new();
            for r in 0..n {
                if let (true, Some((cls, fl))) = (info.live_in[bi][r], &repl[r]) {
                    let c = find(&mut uf, r as Reg);
                    if let Some(&o) = done.get(&c) {
                        insts.push(Inst::Move { dst: r as Reg, src: o });
                        continue;
                    }
                    done.insert(c, r as Reg);
                    insts.push(Inst::NewObj { dst: r as Reg, cls: *cls });
                    for (s, fr) in fl {
                        insts.push(Inst::IvarSetOf { obj: r as Reg, name: *s, src: *fr });
                    }
                }
            }
            f.blocks[bi] = Block { insts, term: Term::Jump(BlockId(bi as u32 + off)), handler: None };
            continue;
        }
        let old = std::mem::take(&mut f.blocks[bi].insts);
        let mut out = Vec::with_capacity(old.len());
        for i in old {
            match i {
                Inst::NewObj { dst, cls } if repl[dst as usize].is_some() => {
                    let (c, fl) = repl[dst as usize].clone().unwrap();
                    out.push(Inst::Move { dst: c, src: cls });
                    for (_, fr) in fl {
                        out.push(Inst::Nil(fr));
                    }
                }
                Inst::Move { dst, src } if repl[dst as usize].is_some() => {
                    let (c, fl) = repl[dst as usize].clone().unwrap();
                    let (c2, fl2) = repl[src as usize].clone().unwrap();
                    out.push(Inst::Move { dst: c, src: c2 });
                    for ((_, a), (_, b)) in fl.iter().zip(&fl2) {
                        out.push(Inst::Move { dst: *a, src: *b });
                    }
                }
                Inst::IvarGetOf { dst, obj, name } if repl[obj as usize].is_some() => {
                    let (_, fl) = repl[obj as usize].as_ref().unwrap();
                    match fl.iter().find(|x| x.0 == name) {
                        Some((_, fr)) => out.push(Inst::Move { dst, src: *fr }),
                        None => out.push(Inst::Nil(dst)),
                    }
                }
                Inst::IvarSetOf { obj, name, src } if repl[obj as usize].is_some() => {
                    let (_, fl) = repl[obj as usize].as_ref().unwrap();
                    let fr = fl.iter().find(|x| x.0 == name).unwrap().1;
                    out.push(Inst::Move { dst: fr, src });
                }
                Inst::InlineCheck { dst, recv, name, callee, fcall, .. } if repl[recv as usize].is_some() => {
                    let c = repl[recv as usize].as_ref().unwrap().0;
                    out.push(Inst::InlineCheck { dst, recv: c, name, callee, fcall, of_class: true });
                }
                Inst::FramePush { slot, func, recv, data } if repl[recv as usize].is_some() => {
                    out.push(Inst::Nil(nil));
                    out.push(Inst::FramePush { slot, func, recv: nil, data });
                }
                i => out.push(i),
            }
        }
        f.blocks[bi].insts = out;
        if let Term::Branch { cond, then, els } = f.blocks[bi].term {
            if repl[cond as usize].is_some() {
                f.blocks[bi].insts.push(Inst::True(tru));
                f.blocks[bi].term = Term::Branch { cond: tru, then, els };
            }
        }
    }
    f.blocks.append(&mut g);
    f.nregs = nregs;
    // OSR: block ids must keep their meaning (the interpreter enters by id)
    if osr.is_none() {
        crate::prune_unreachable(f);
    }
    true
}

/// Definite-assignment transfer: `nil` and copies of unassigned registers
/// count as unassigned.
fn assign(d: &mut [bool], i: &Inst) {
    match i {
        Inst::Nil(x) if (*x as usize) < d.len() => d[*x as usize] = false,
        Inst::Move { dst, src } if (*dst as usize) < d.len() && (*src as usize) < d.len() => d[*dst as usize] = d[*src as usize],
        _ => {
            if let Ok(Some(x)) = crate::dst_of(i) {
                if (x as usize) < d.len() {
                    d[x as usize] = true;
                }
            }
        }
    }
}
