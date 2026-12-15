//! Exceptions: creation, the pending-exception protocol, backtraces from the
//! frame chain, non-local exit tags and CRuby-format uncaught reports.
use crate::*;

/// New exception of `cls` with message `msg` (not raised).
pub fn exc_new(cls: Value, msg: &str) -> Value {
    let e = new_object_kind(cls, Kind::Exception);
    ivar_set_raw(e, sym::IV_MESG, str_from(msg));
    e
}
pub fn is_exception(v: Value) -> bool {
    v.is_heap() && hdr(v).class.is_heap() && is_a(v, vm().c.exception)
}

impl Thread {
    /// Raises a new `cls` with `msg`; returns the marker for `Err(..)`.
    pub fn raise(&mut self, cls: Value, msg: impl AsRef<str>) -> Exc {
        let e = exc_new(cls, msg.as_ref());
        raise_value(self, e)
    }
    pub fn type_error(&mut self, msg: impl AsRef<str>) -> Exc {
        self.raise(vm().c.type_error, msg)
    }
    pub fn arg_error(&mut self, msg: impl AsRef<str>) -> Exc {
        self.raise(vm().c.argument_error, msg)
    }
    pub fn range_error(&mut self, msg: impl AsRef<str>) -> Exc {
        self.raise(vm().c.range_error, msg)
    }
    pub fn index_error(&mut self, msg: impl AsRef<str>) -> Exc {
        self.raise(vm().c.index_error, msg)
    }
    pub fn runtime_error(&mut self, msg: impl AsRef<str>) -> Exc {
        self.raise(vm().c.runtime_error, msg)
    }
    /// Is a real exception (not a break/return/throw tag) pending?
    pub fn exception_pending(&self) -> bool {
        is_exception(self.head.pending)
    }
    pub fn clear_pending(&mut self) -> Value {
        std::mem::replace(&mut self.head.pending, Value::NIL)
    }
}

/// Makes `exc` pending, filling its backtrace once and its cause.
pub fn raise_value(th: &mut Thread, exc: Value) -> Exc {
    if exc.is_heap() && kind_of_heap(exc) != Kind::Internal as u8 {
        if !ivar_defined(exc, sym::IV_BT) {
            let bt = backtrace(th, 0);
            let a = ary_new(Vec::with_capacity(bt.len()));
            for l in bt {
                ary_push(a, str_from(l));
            }
            ivar_set_raw(exc, sym::IV_BT, a);
        }
        if !ivar_defined(exc, sym::IV_CAUSE) {
            let c = if th.errinfo != exc { th.errinfo } else { Value::NIL };
            ivar_set_raw(exc, sym::IV_CAUSE, c);
        }
    }
    th.head.pending = exc;
    if trace_on(trace_ev::RAISE) && is_exception(exc) {
        // a hook that raises replaces the exception (CRuby behaviour)
        // reported for the Ruby frame that raised (not the `raise` builtin)
        let mut fr = th.head.frame;
        while !fr.is_null() && unsafe { (*fr).meta.is_null() } {
            fr = unsafe { (*fr).prev };
        }
        let _ = trace_fire(th, trace_ev::RAISE, fr, exc);
    }
    Exc
}
pub fn raise_frozen(th: &mut Thread, v: Value) -> Exc {
    let ins = inspect_str(th, v).unwrap_or_else(|_| {
        th.clear_pending();
        any_to_s(v)
    });
    let e = exc_new(vm().c.frozen_error, &format!("can't modify frozen {}: {}", class_name(obj_class(v)), ins));
    ivar_set_raw(e, sym::IV_RECV, v);
    raise_value(th, e)
}
pub fn check_frozen(th: &mut Thread, v: Value) -> R<()> {
    if is_frozen(v) { Err(raise_frozen(th, v)) } else { Ok(()) }
}
pub fn raise_name_error(th: &mut Thread, msg: String, name: Value, recv: Value) -> Exc {
    let e = exc_new(vm().c.name_error, &msg);
    ivar_set_raw(e, sym::IV_NAME, name);
    ivar_set_raw(e, sym::IV_RECV, recv);
    raise_value(th, e)
}
/// Describes a receiver the way NoMethodError does in Ruby 3.4+.
pub fn recv_desc(v: Value) -> String {
    if v.is_nil() {
        return "nil".into();
    }
    if v == Value::TRUE {
        return "true".into();
    }
    if v == Value::FALSE {
        return "false".into();
    }
    if v == vm().main_obj {
        return "main".into();
    }
    if is_class(v) {
        return format!("class {}", class_name(v));
    }
    if is_module(v) {
        return format!("module {}", class_name(v));
    }
    format!("an instance of {}", class_name(obj_class(v)))
}
/// recv_desc with CRuby's name_err_mesg_to_str details: a class/module answering a
/// user-defined #name shows that name; an object with a singleton class shows
/// rb_any_to_s.
fn recv_desc_dyn(th: &mut Thread, v: Value) -> String {
    let user_name = |th: &mut Thread, c: Value| -> Option<String> {
        let m = find_method(class_of(c), sym::NAME)?;
        if rme(m).kind == MeKind::Builtin || rme(m).kind == MeKind::Undef {
            return None;
        }
        match call(th, c, sym::NAME, &[]) {
            Ok(s) if is_string(s) => Some(String::from_utf8_lossy(&rstr(s).s).into_owned()),
            Ok(_) => None,
            Err(_) => {
                th.clear_pending();
                None
            }
        }
    };
    if v.is_heap() && v != vm().main_obj {
        if is_class(v) || is_module(v) {
            if let Some(n) = user_name(th, v) {
                return format!("{} {}", if is_class(v) { "class" } else { "module" }, n);
            }
        } else {
            let k = class_of(v);
            // (a singleton class only created by instance_eval & co. has no methods;
            // CRuby makes none there)
            if cdata(k).singleton && !cdata(k).mtable.is_empty() {
                return any_to_s(v);
            }
            if let Some(n) = user_name(th, obj_class(v)) {
                return format!("an instance of {}", n);
            }
        }
    }
    recv_desc(v)
}
pub fn raise_no_method(th: &mut Thread, recv: Value, name: Value, vcall: bool, visi: Option<Visi>) -> Exc {
    raise_no_method_args(th, recv, name, vcall, visi, &[])
}
pub fn raise_no_method_args(th: &mut Thread, recv: Value, name: Value, vcall: bool, visi: Option<Visi>, args: &[Value]) -> Exc {
    let n = sym_str(name);
    let d = recv_desc_dyn(th, recv);
    let msg = match visi {
        Some(Visi::Private) => format!("private method '{}' called for {}", n, d),
        Some(Visi::Protected) => format!("protected method '{}' called for {}", n, d),
        _ if vcall => format!("undefined local variable or method '{}' for {}", n, d),
        _ => format!("undefined method '{}' for {}", n, d),
    };
    let cls = if vcall && visi.is_none() { vm().c.name_error } else { vm().c.no_method_error };
    let e = exc_new(cls, &msg);
    ivar_set_raw(e, sym::IV_NAME, name);
    ivar_set_raw(e, sym::IV_RECV, recv);
    if !args.is_empty() && cls == vm().c.no_method_error {
        ivar_set_raw(e, sym::IV_ARGS, ary_new(args.to_vec()));
    }
    raise_value(th, e)
}
/// "wrong number of arguments (given 1, expected 2..3)"; `max < 0` = unlimited.
pub fn arity_msg(given: usize, min: usize, max: isize) -> String {
    let exp = if max < 0 {
        format!("{}+", min)
    } else if max as usize == min {
        format!("{}", min)
    } else {
        format!("{}..{}", min, max)
    };
    format!("wrong number of arguments (given {}, expected {})", given, exp)
}
pub fn raise_argc(th: &mut Thread, given: usize, min: usize, max: isize) -> Exc {
    th.arg_error(arity_msg(given, min, max))
}
/// Checks `args.len()` in `min..=max` (`max < 0` unlimited).
#[inline]
pub fn check_args(th: &mut Thread, args: &[Value], min: usize, max: isize) -> R<()> {
    if args.len() < min || max >= 0 && args.len() > max as usize {
        Err(raise_argc(th, args.len(), min, max))
    } else {
        Ok(())
    }
}
/// "no implicit conversion of X into Y"
pub fn raise_conv(th: &mut Thread, v: Value, target: &str) -> Exc {
    let what = match v {
        Value::NIL => "nil".to_string(),
        Value::TRUE => "true".to_string(),
        Value::FALSE => "false".to_string(),
        _ => class_name(obj_class(v)),
    };
    th.type_error(format!("no implicit conversion of {} into {}", what, target))
}

// ---- backtraces --------------------------------------------------------------
fn meta_str(s: StrRef) -> String {
    if s.ptr.is_null() || s.len == 0 {
        return String::new();
    }
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(s.ptr, s.len) }).into_owned()
}
pub fn meta_name(m: *const FuncMeta) -> String {
    if m.is_null() { String::new() } else { meta_str(unsafe { (*m).name }) }
}
pub fn meta_file(m: *const FuncMeta) -> String {
    if m.is_null() { String::new() } else { meta_str(unsafe { (*m).file }) }
}
/// `Foo#bar` / `Foo.bar` / `bar`.
pub fn me_label(me: Value) -> String {
    let m = rme(me);
    let name = sym_str(m.name);
    let owner = m.owner;
    if !owner.is_heap() {
        return name.into();
    }
    let d = cdata(owner);
    if d.singleton {
        if is_class_or_module(d.attached) && cdata(d.attached).name.is_some() {
            return format!("{}.{}", class_name(d.attached), name);
        }
        return name.into();
    }
    match &d.name {
        Some(n) => format!("{}#{}", n, name),
        None => name.into(),
    }
}
fn home_label(meta: *const FuncMeta, me: Value) -> String {
    if is_internal(me, INT_ME) {
        return me_label(me);
    }
    let n = meta_name(meta);
    if n.is_empty() { "<main>".into() } else { n }
}
pub fn frame_label(fr: &Frame) -> String {
    if fr.meta.is_null() {
        return if is_internal(fr.data, INT_ME) { me_label(fr.data) } else { "?".into() };
    }
    let meta = unsafe { &*fr.meta };
    match meta.kind {
        FuncKind::Method => {
            if is_internal(fr.data, INT_ME) { me_label(fr.data) } else { meta_name(fr.meta) }
        }
        FuncKind::Block | FuncKind::Lambda => {
            if is_proc(fr.data) {
                let p = rproc(fr.data);
                let h = home_label(p.home_meta, p.home_me);
                if p.depth > 1 {
                    format!("block ({} levels) in {}", p.depth, h)
                } else {
                    format!("block in {}", h)
                }
            } else {
                format!("block in {}", meta_name(fr.meta))
            }
        }
        _ => {
            let n = meta_name(fr.meta);
            if n.is_empty() { "<main>".into() } else { n }
        }
    }
}
/// Backtrace lines of the current frame chain, innermost first.
pub fn backtrace(th: &Thread, skip: usize) -> Vec<String> {
    backtrace_from(th.head.frame, skip)
}
/// Backtrace lines of the frame chain starting at `f` (e.g. a suspended thread's).
pub fn backtrace_from(f: *mut Frame, skip: usize) -> Vec<String> {
    let mut f = f;
    let mut out = Vec::new();
    let mut pending_builtins: Vec<String> = Vec::new();
    let mut guard = 0;
    // `raise` itself never appears in the backtrace (CRuby behaviour)
    if !f.is_null() {
        let fr = unsafe { &*f };
        if fr.meta.is_null() && is_internal(fr.data, INT_ME) && matches!(sym_str(rme(fr.data).name), "raise" | "fail") {
            f = fr.prev;
        }
    }
    while !f.is_null() && guard < 100_000 {
        let fr = unsafe { &*f };
        if fr.meta.is_null() {
            pending_builtins.push(frame_label(fr));
        } else {
            let loc = format!("{}:{}", meta_file(fr.meta), fr.line);
            for b in pending_builtins.drain(..) {
                out.push(format!("{}:in '{}'", loc, b));
            }
            out.push(format!("{}:in '{}'", loc, frame_label(fr)));
        }
        f = fr.prev;
        guard += 1;
    }
    for b in pending_builtins {
        out.push(format!("<internal>:in '{}'", b));
    }
    out.into_iter().skip(skip).collect()
}
/// Current `file`, `line` of the innermost compiled frame.
pub fn current_location(th: &Thread) -> (String, u32) {
    let mut f = th.head.frame;
    while !f.is_null() {
        let fr = unsafe { &*f };
        if !fr.meta.is_null() {
            return (meta_file(fr.meta), fr.line);
        }
        f = fr.prev;
    }
    ("-".into(), 0)
}

// ---- non-local exits ---------------------------------------------------------------
pub fn throw_new(kind: u64, target: *mut Frame, target_proc: Value, tag: Value, val: Value) -> Value {
    let v = alloc_raw(std::mem::size_of::<RThrow>(), Kind::Internal, Value::FALSE);
    set_kbits(v, INT_THROW);
    let t = rthrow(v);
    t.kind = kind;
    t.target = target;
    t.target_proc = target_proc;
    t.tag = tag;
    t.val = val;
    v
}
pub fn pending_throw(th: &Thread) -> Option<&'static mut RThrow> {
    let p = th.head.pending;
    if is_internal(p, INT_THROW) { Some(rthrow(p)) } else { None }
}
fn frame_live(th: &Thread, target: *mut Frame) -> bool {
    let mut f = th.head.frame;
    while !f.is_null() {
        if f == target {
            return true;
        }
        f = unsafe { (*f).prev };
    }
    false
}
/// A pending `break` whose target frame has already returned (the block's
/// receiving call is gone) becomes a rescuable LocalJumpError.
#[cold]
pub fn fix_dead_break(th: &mut Thread) {
    if let Some(t) = pending_throw(th) {
        if t.kind == THROW_BREAK && !t.target.is_null() && t.target_proc.is_nil() && !frame_live(th, t.target) {
            let val = t.val;
            th.head.pending = Value::NIL;
            let e = exc_new(vm().c.local_jump_error, "break from proc-closure");
            ivar_set_raw(e, sym::IV_REASON, intern("break"));
            ivar_set_raw(e, sym::IV_VALUE, val);
            raise_value(th, e);
        }
    }
}
/// Some frame between the current one and `creator` still holds the block
/// `blk` (the call the block was passed to has not returned yet).
fn block_receiver_live(th: &Thread, creator: *mut Frame, blk: Value) -> bool {
    let mut f = th.head.frame;
    while !f.is_null() && f != creator {
        if unsafe { (*f).blk } == blk {
            return true;
        }
        f = unsafe { (*f).prev };
    }
    false
}
/// `break`/`return`/`next`/`retry`/`redo` from frame `fr`.
pub fn do_throw(th: &mut Thread, fr: *mut Frame, kind: u64, val: Value) -> Exc {
    let data = if fr.is_null() { Value::NIL } else { unsafe { (*fr).data } };
    let p = if is_proc(data) { Some(rproc(data)) } else { None };
    let (target, tproc) = match (kind, p) {
        (THROW_BREAK, Some(p)) => {
            if p.lambda {
                (fr, data)
            } else {
                if !frame_live(th, p.creator) || !block_receiver_live(th, p.creator, data) || unsafe { (*p.creator).data != p.creator_data || (*p.creator).env != p.creator_env } {
                    let e = exc_new(vm().c.local_jump_error, "break from proc-closure");
                    ivar_set_raw(e, sym::IV_REASON, intern("break"));
                    ivar_set_raw(e, sym::IV_VALUE, val);
                    return raise_value(th, e);
                }
                (p.creator, Value::NIL)
            }
        }
        (THROW_RETURN, Some(p)) => {
            if p.lambda {
                (fr, data)
            } else if p.home_lambda.truthy() {
                (std::ptr::null_mut(), p.home_lambda)
            } else {
                if !p.home.is_null() && !frame_live(th, p.home) {
                    let e = exc_new(vm().c.local_jump_error, "unexpected return");
                    ivar_set_raw(e, sym::IV_REASON, intern("return"));
                    ivar_set_raw(e, sym::IV_VALUE, val);
                    return raise_value(th, e);
                }
                (p.home, Value::NIL)
            }
        }
        _ => (fr, Value::NIL),
    };
    th.head.pending = throw_new(kind, target, tproc, Value::NIL, val);
    Exc
}
/// If the pending exit is `kind` aimed at `fr`, clears it and returns its value.
pub fn do_catch(th: &mut Thread, fr: *mut Frame, kind: u64) -> Option<Value> {
    let t = pending_throw(th)?;
    if t.kind == kind && t.target == fr && !fr.is_null() {
        let v = t.val;
        th.head.pending = Value::NIL;
        return Some(v);
    }
    None
}

// ---- messages and reports -------------------------------------------------------------
pub fn exc_message(th: &mut Thread, e: Value) -> String {
    match call(th, e, sym::MESSAGE, &[]) {
        Ok(m) if is_string(m) => str_lossy(m),
        Ok(m) => inspect_str(th, m).unwrap_or_default(),
        Err(_) => {
            th.clear_pending();
            let m = ivar_get(e, sym::IV_MESG);
            if is_string(m) { str_lossy(m) } else { class_name(obj_class(e)) }
        }
    }
}
/// CRuby-format report (`file:line:in 'm': msg (Class)` + `from` lines).
pub fn format_exception(th: &mut Thread, e: Value) -> String {
    let cls = class_name(obj_class(e));
    let msg = exc_message(th, e);
    let bt = ivar_get(e, sym::IV_BT);
    let lines: Vec<String> = if is_array(bt) { ary(bt).iter().filter(|x| is_string(**x)).map(|x| str_lossy(*x)).collect() } else { vec![] };
    let mut out = String::new();
    if let Some(first) = lines.first() {
        out.push_str(first);
        out.push_str(": ");
    }
    if msg.is_empty() || msg == cls && cls == "RuntimeError" && msg.is_empty() {
        out.push_str(&format!("unhandled exception\n"));
    } else {
        let mut it = msg.splitn(2, '\n');
        let l1 = it.next().unwrap_or("");
        out.push_str(&format!("{} ({})\n", l1, cls));
        if let Some(rest) = it.next() {
            out.push_str(rest);
            out.push('\n');
        }
    }
    for l in lines.iter().skip(1) {
        out.push_str(&format!("\tfrom {}\n", l));
    }
    let cause = ivar_get(e, sym::IV_CAUSE);
    if is_exception(cause) && cause != e {
        let c = format_exception(th, cause);
        let cl = class_name(obj_class(cause));
        let mut cs = c.lines();
        if let Some(first) = cs.next() {
            let _ = cl;
            out.push_str(first);
            out.push('\n');
            for l in cs {
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    out
}
pub fn write_stderr(b: &[u8]) {
    match vm().hooks.write_stderr {
        Some(f) => f(b),
        None => {
            use std::io::Write;
            let _ = std::io::stderr().write_all(b);
        }
    }
}
pub fn report_exception(th: &mut Thread, e: Value) {
    let s = format_exception(th, e);
    write_stderr(s.as_bytes());
}
