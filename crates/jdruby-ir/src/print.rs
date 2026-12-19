//! Textual dump of the IR (for tests and `jdruby --dump-ir`).
//!
//! Format: one `func` header per function, then `bbN:` labels with one
//! instruction per line; registers are `%N`, symbols `:name`, strings quoted.

use crate::*;
use std::fmt::Write;

pub fn print_program(p: &Program) -> String {
    let mut out = String::new();
    for i in 0..p.funcs.len() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&print_function(p, FuncId(i as u32)));
    }
    out
}

fn sym(p: &Program, s: SymId) -> String {
    format!(":{}", p.symbols.get(s.0 as usize).map(|x| x.as_str()).unwrap_or("?"))
}

fn strlit(p: &Program, s: StrId) -> String {
    let b = p.strings.get(s.0 as usize).map(|x| x.as_slice()).unwrap_or(b"?");
    format!("{:?}", String::from_utf8_lossy(b))
}

fn regs(r: &[Reg]) -> String {
    r.iter().map(|r| format!("%{}", r)).collect::<Vec<_>>().join(", ")
}

fn base(b: &ConstBase) -> String {
    match b {
        ConstBase::Lexical => String::new(),
        ConstBase::Top => "::".into(),
        ConstBase::Scoped(r) => format!("%{}::", r),
    }
}

fn flags(f: &CallFlags) -> String {
    let mut v = vec![];
    if f.fcall {
        v.push("fcall");
    }
    if f.vcall {
        v.push("vcall");
    }
    if f.splat {
        v.push("splat");
    }
    if f.kwargs {
        v.push("kw");
    }
    if f.assign {
        v.push("assign");
    }
    let lead = format!("lead={}", f.lead);
    if f.lead != 0 {
        v.push(&lead);
    }
    if v.is_empty() {
        String::new()
    } else {
        format!(" [{}]", v.join(","))
    }
}

fn blk(b: &Option<BlockArg>) -> String {
    match b {
        None => String::new(),
        Some(BlockArg::Literal(f)) => format!(" &fn{}", f.0),
        Some(BlockArg::Pass(r)) => format!(" &%{}", r),
    }
}

fn params(p: &Program, x: &Params) -> String {
    let mut v = vec![];
    if x.req > 0 {
        v.push(format!("req={}", x.req));
    }
    if x.opt > 0 {
        v.push(format!("opt={}", x.opt));
    }
    if x.rest {
        v.push("rest".into());
    }
    if x.post > 0 {
        v.push(format!("post={}", x.post));
    }
    for (k, req) in &x.kw {
        v.push(format!("kw{}{}", sym(p, *k), if *req { "!" } else { "" }));
    }
    if x.kwrest {
        v.push("kwrest".into());
    }
    if x.block {
        v.push("block".into());
    }
    if x.no_kwargs {
        v.push("nokw".into());
    }
    if x.forward_all {
        v.push("...".into());
    }
    if x.autosplat {
        v.push("autosplat".into());
    }
    v.join(" ")
}

pub fn print_inst(p: &Program, i: &Inst) -> String {
    use Inst::*;
    match i {
        Nil(d) => format!("%{} = nil", d),
        True(d) => format!("%{} = true", d),
        False(d) => format!("%{} = false", d),
        SelfVal(d) => format!("%{} = self", d),
        Int(d, v) => format!("%{} = {}", d, v),
        BigInt(d, s) => format!("%{} = bigint {}", d, strlit(p, *s)),
        Float(d, v) => format!("%{} = {:?}", d, v),
        Sym(d, s) => format!("%{} = {}", d, sym(p, *s)),
        Str { dst, s, binary, frozen, mutable } => format!(
            "%{} = str {}{}{}",
            dst,
            strlit(p, *s),
            if *binary { " binary" } else { "" },
            if *frozen { " frozen" } else if *mutable { " mutable" } else { "" }
        ),
        Move { dst, src } => format!("%{} = %{}", dst, src),
        EnvGet { dst, depth, slot } => format!("%{} = env[{}][{}]", dst, depth, slot),
        EnvSet { depth, slot, src } => format!("env[{}][{}] = %{}", depth, slot, src),
        IvarGet { dst, name } => format!("%{} = ivar {}", dst, sym(p, *name)),
        IvarSet { name, src } => format!("ivar {} = %{}", sym(p, *name), src),
        GvarGet { dst, name } => format!("%{} = gvar {}", dst, sym(p, *name)),
        GvarSet { name, src } => format!("gvar {} = %{}", sym(p, *name), src),
        CvarGet { dst, name } => format!("%{} = cvar {}", dst, sym(p, *name)),
        CvarSet { name, src } => format!("cvar {} = %{}", sym(p, *name), src),
        ConstGet { dst, base: b, name } => format!("%{} = const {}{}", dst, base(b), &sym(p, *name)[1..]),
        ConstSet { base: b, name, src } => format!("const {}{} = %{}", base(b), &sym(p, *name)[1..], src),
        SpecialGet { dst, which } => format!("%{} = special {:?}", dst, which),
        SpecialSet { which, src } => format!("special {:?} = %{}", which, src),
        Send { dst, recv, name, args, blk: b, flags: f } => {
            format!("%{} = send %{}.{}({}){}{}", dst, recv, &sym(p, *name)[1..], regs(args), blk(b), flags(f))
        }
        Super { dst, args, blk: b, flags: f, zsuper } => format!(
            "%{} = {}({}){}{}",
            dst,
            if *zsuper { "zsuper" } else { "super" },
            regs(args),
            blk(b),
            flags(f)
        ),
        Yield { dst, args, flags: f } => format!("%{} = yield({}){}", dst, regs(args), flags(f)),
        MakeProc { dst, func, lambda } => format!("%{} = {} fn{}", dst, if *lambda { "lambda" } else { "proc" }, func.0),
        BlockProc(d) => format!("%{} = blockproc", d),
        Array { dst, elems } => format!("%{} = [{}]", dst, regs(elems)),
        Splat { dst, src } => format!("%{} = splat %{}", dst, src),
        ArrayPush { ary, src } => format!("push %{}, %{}", ary, src),
        ArrayConcat { ary, src } => format!("concat %{}, %{}", ary, src),
        Hash { dst, pairs } => {
            let v: Vec<String> = pairs.chunks(2).map(|c| format!("%{} => %{}", c[0], c.get(1).copied().unwrap_or(u32::MAX))).collect();
            format!("%{} = {{{}}}", dst, v.join(", "))
        }
        HashMerge { hash, src } => format!("merge %{}, %{}", hash, src),
        Range { dst, lo, hi, exclusive } => format!("%{} = %{}{}%{}", dst, lo, if *exclusive { "..." } else { ".." }, hi),
        StrConcat { dst, parts } => format!("%{} = strcat({})", dst, regs(parts)),
        StrToSym { dst, src } => format!("%{} = tosym %{}", dst, src),
        Regexp { dst, src, opts, site } => format!("%{} = regexp %{} opts={} site={}", dst, src, opts, site),
        RegexpOnceEnter { dst, site } => format!("%{dst} = regexp_once_enter site={site}"),
        RegexpOnceFinish { state, site, src } => match src {
            Some(src) => format!("regexp_once_finish %{state}, %{src} site={site}"),
            None => format!("regexp_once_abort %{state} site={site}"),
        },
        DefMethod { dst, name, func } => format!("%{} = def {} fn{}", dst, sym(p, *name), func.0),
        DefSingletonMethod { dst, recv, name, func } => format!("%{} = defs %{}.{} fn{}", dst, recv, sym(p, *name), func.0),
        DefClass { dst, base: b, name, superclass, body } => format!(
            "%{} = class {}{}{} fn{}",
            dst,
            base(b),
            &sym(p, *name)[1..],
            superclass.map(|r| format!(" < %{}", r)).unwrap_or_default(),
            body.0
        ),
        DefModule { dst, base: b, name, body } => format!("%{} = module {}{} fn{}", dst, base(b), &sym(p, *name)[1..], body.0),
        SingletonClass { dst, obj, body } => format!("%{} = sclass %{} fn{}", dst, obj, body.0),
        Alias { new, old } => format!("alias {} {}", sym(p, *new), sym(p, *old)),
        AliasDyn { new, old } => format!("alias %{} %{}", new, old),
        GvarAlias { new, old } => format!("galias {} {}", sym(p, *new), sym(p, *old)),
        Undef { name } => format!("undef %{}", name),
        ExcTake(d) => format!("%{} = exctake", d),
        ExcMatch { dst, exc, matcher } => format!("%{} = excmatch %{}, %{}", dst, exc, matcher),
        ErrinfoSet { src } => format!("errinfo = %{}", src),
        PendingSave(d) => format!("%{} = pendingsave", d),
        PendingRestore { saved } => format!("pendingrestore %{}", saved),
        CatchBreak(d) => format!("%{} = catchbreak", d),
        Defined { dst, what } => {
            let w = match what {
                DefinedKind::Ivar(s) => format!("ivar {}", sym(p, *s)),
                DefinedKind::Gvar(s) => format!("gvar {}", sym(p, *s)),
                DefinedKind::Cvar(s) => format!("cvar {}", sym(p, *s)),
                DefinedKind::Const(b, s) => format!("const {}{}", base(b), &sym(p, *s)[1..]),
                DefinedKind::Method(r, s) => match r {
                    Some(r) => format!("method %{}.{}", r, &sym(p, *s)[1..]),
                    None => format!("method {}", &sym(p, *s)[1..]),
                },
                DefinedKind::Yield => "yield".into(),
                DefinedKind::Super => "super".into(),
            };
            format!("%{} = defined {}", dst, w)
        }
        Not { dst, src } => format!("%{} = not %{}", dst, src),
        IsNil { dst, src } => format!("%{} = isnil %{}", dst, src),
        IsType { dst, src, ty } => format!("%{} = istype %{} {:?}", dst, src, ty),
        Line(l) => format!("line {}", l),
        Position(l) => format!("position {}", l),
        Poll => "poll".into(),
        InlineCheck { dst, recv, name, callee, fcall, .. } => {
            format!("%{} = inline_check %{}.{} {:?}{}", dst, recv, sym(p, *name), callee, if *fcall { " fcall" } else { "" })
        }
        NewCheck { dst, cls, init } => format!("%{} = new_check %{} f{}", dst, cls, init.0),
        NewObj { dst, cls } => format!("%{} = new_obj %{}", dst, cls),
        IvarGetOf { dst, obj, name } => format!("%{} = ivar %{}.{}", dst, obj, sym(p, *name)),
        IvarSetOf { obj, name, src } => format!("ivar %{}.{} = %{}", obj, sym(p, *name), src),
        FramePush { slot, func, recv, data } => format!("frame_push #{} f{} self=%{} data=%{}", slot, func.0, recv, data),
        FrameSet { slot } => format!("frame_set {:?}", slot),
    }
}

pub fn print_term(t: &Term) -> String {
    match t {
        Term::Unset => "<unset>".into(),
        Term::Jump(b) => format!("jump bb{}", b.0),
        Term::Branch { cond, then, els } => format!("br %{}, bb{}, bb{}", cond, then.0, els.0),
        Term::BranchUndef { reg, then, els } => format!("brundef %{}, bb{}, bb{}", reg, then.0, els.0),
        Term::Return(r) => format!("ret %{}", r),
        Term::Raise(r) => format!("raise %{}", r),
        Term::Throw { kind, val } => format!("throw {:?} %{}", kind, val),
        Term::Propagate => "propagate".into(),
    }
}

pub fn print_function(p: &Program, id: FuncId) -> String {
    let f = p.func(id);
    let mut s = String::new();
    let _ = write!(s, "fn{} {:?} {:?} line={}", id.0, f.kind, f.name, f.line);
    if let Some(par) = f.parent {
        let _ = write!(s, " parent=fn{}", par.0);
    }
    let ps = params(p, &f.params);
    if !ps.is_empty() {
        let _ = write!(s, " ({})", ps);
    }
    if !f.env_slots.is_empty() {
        let _ = write!(s, " env=[{}]", f.env_slots.join(","));
    }
    if f.full_env {
        s.push_str(" full_env");
    }
    if f.catches_return {
        s.push_str(" catches_return");
    }
    let _ = writeln!(s, " nregs={}", f.nregs);
    for (i, b) in f.blocks.iter().enumerate() {
        let _ = write!(s, "bb{}:", i);
        if let Some(h) = b.handler {
            let _ = write!(s, " handler=bb{}", h.0);
        }
        s.push('\n');
        for inst in &b.insts {
            let _ = writeln!(s, "  {}", print_inst(p, inst));
        }
        let _ = writeln!(s, "  {}", print_term(&b.term));
    }
    s
}
