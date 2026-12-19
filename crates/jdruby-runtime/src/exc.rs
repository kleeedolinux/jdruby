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
            // compact frame record; the line Strings are built on first
            // read of the backtrace (`ivar_get` -> `bt_materialize`), most
            // rescued exceptions never are (JDRUBY_EAGER_BT=1: old way)
            let bt = if eager_bt() {
                trace_strings(backtrace_records(th.head.frame, 0))
            } else {
                bt_capture(th.head.frame)
            };
            if ivar_defined(exc, sym::IV_BTLOC) {
                ivar_remove(exc, sym::IV_BTLOC);
            }
            ivar_set_raw(exc, sym::IV_BT, bt);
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
static BACKTRACE_LIMIT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
pub fn set_backtrace_limit(limit: i32) {
    BACKTRACE_LIMIT.store(limit, std::sync::atomic::Ordering::Relaxed);
}
pub fn backtrace_limit() -> i32 {
    BACKTRACE_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

// Keep the path used by __FILE__ independent from the canonical source
// path, captured when opening the file and valid after chdir or unlink.
// eval's filename is a display name and does not register a source.
static SOURCE_PATHS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
    std::sync::LazyLock::new(Default::default);
pub fn register_source_path(file: &str) {
    if file.is_empty() || matches!(file, "-e" | "-") {
        return;
    }
    let path = canon(std::path::Path::new(file));
    if std::path::Path::new(&path).is_absolute() {
        SOURCE_PATHS.lock().unwrap_or_else(|e| e.into_inner()).insert(file.to_string(), path);
    }
}
pub fn source_realpath(file: &str) -> Option<String> {
    SOURCE_PATHS.lock().unwrap_or_else(|e| e.into_inner()).get(file).cloned()
}

/// The driver's embedded Ruby methods have genuine source locations for
/// reflection. In a backtrace, like native builtins, they are attributed
/// to the first Ruby call site. Match the source unit itself so eval with
/// a matching filename cannot change how its frames are reported.
static KERNEL_SOURCE: std::sync::atomic::AtomicPtr<StrRef> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
pub fn register_kernel_source(file: *const StrRef) {
    KERNEL_SOURCE.store(file.cast_mut(), std::sync::atomic::Ordering::Relaxed);
}
#[inline]
fn builtin_frame(meta: *const FuncMeta) -> bool {
    if meta.is_null() {
        return true;
    }
    let m = unsafe { &*meta };
    m.kind == FuncKind::Method && !m.file.is_null() && m.file == KERNEL_SOURCE.load(std::sync::atomic::Ordering::Relaxed)
}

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
    // cg31: one StrRef per file behind a pointer (null: unknown)
    if m.is_null() || unsafe { (*m).file.is_null() } { String::new() } else { meta_str(unsafe { *(*m).file }) }
}
/// `Foo#bar` / `Foo.bar` / `bar`.
pub fn me_label(me: Value) -> String {
    let m = rme(me);
    let name = sym_str(m.orig_name);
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
    // compat12: a define_method body is labelled by its lexical home ("block in <class:A>",
    // as CRuby), not by the method it became
    if is_internal(me, INT_ME) && rme(me).kind == MeKind::Bmethod {
        let n = meta_name(meta);
        return if n.is_empty() { "<main>".into() } else { n };
    }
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
        FuncKind::Eval => match eval_caller(fr) {
            Some(c) => frame_label(c),
            _ => "<eval>".into(),
        },
        _ => {
            let n = meta_name(fr.meta);
            if n.is_empty() { "<main>".into() } else { n }
        }
    }
}
/// cg28: "file:line" of the first backtrace line (what `backtrace(th, 0).first()`
/// up to ":in " gives), without formatting the other frames: constant definition
/// sites are recorded on every class/module/constant definition (10% of a
/// `rails test` run built whole backtraces for it). `JDRUBY_BT_SITE=0`: old way.
pub fn backtrace_site(th: &Thread) -> Option<String> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("JDRUBY_BT_SITE").as_deref() != Ok("0")) {
        return backtrace(th, 0).first().map(|l| l.split(":in ").next().unwrap_or(l).to_string());
    }
    let mut f = th.head.frame;
    if !f.is_null() {
        let fr = unsafe { &*f };
        if fr.meta.is_null() && is_internal(fr.data, INT_ME) && matches!(sym_str(rme(fr.data).name), "raise" | "fail" | "const_missing") {
            f = fr.prev;
        }
    }
    let mut builtin = false;
    let mut guard = 0;
    while !f.is_null() && guard < 100_000 {
        let fr = unsafe { &*f };
        if !bt_hidden(fr) {
            if builtin_frame(fr.meta) {
                builtin = true;
            } else {
                return Some(format!("{}:{}", meta_file(fr.meta), fr.line as i32));
            }
        }
        f = fr.prev;
        guard += 1;
    }
    builtin.then(|| "<internal>".to_string())
}
/// Backtrace lines of the current frame chain, innermost first.
pub fn backtrace(th: &Thread, skip: usize) -> Vec<String> {
    backtrace_from(th.head.frame, skip)
}
/// Backtrace lines of the frame chain starting at `f` (e.g. a suspended thread's).
pub fn backtrace_from(f: *mut Frame, skip: usize) -> Vec<String> {
    backtrace_collect(f, skip, |l| l.line)
}
/// A formatted frame and whether its source was supplied to eval.
pub struct TraceLine {
    pub line: String,
    pub evaluated: bool,
}
impl TraceLine {
    fn new(line: String, meta: *const FuncMeta) -> Self {
        let evaluated = !meta.is_null() && unsafe { (*meta).flags & FUNC_EVAL_SOURCE != 0 };
        Self { line, evaluated }
    }
}
pub fn backtrace_records(f: *mut Frame, skip: usize) -> Vec<TraceLine> {
    backtrace_collect(f, skip, |l| l)
}
fn backtrace_collect<T>(fp: *mut Frame, skip: usize, map: impl Fn(TraceLine) -> T) -> Vec<T> {
    let mut out = Vec::new();
    let _: Result<(), ()> = backtrace_walk(fp, skip, |l| {
        out.push(map(l));
        Ok(true)
    });
    out
}
/// Streams the backtrace lines of the current frame chain, innermost first,
/// after skipping `skip` (same lines as `backtrace`): `f` returns false to
/// stop. Only the lines consumed are built (cg27: `each_caller_location`
/// with an early `return`, ActiveSupport's BacktraceCleaner per SQL query).
/// `f` may run Ruby code: only frames below the current one are walked.
pub fn backtrace_each<E>(th: &Thread, skip: usize, mut f: impl FnMut(String) -> Result<bool, E>) -> Result<(), E> {
    backtrace_walk(th.head.frame, skip, |l| f(l.line))
}
pub fn backtrace_walk<E>(mut fp: *mut Frame, skip: usize, mut f: impl FnMut(TraceLine) -> Result<bool, E>) -> Result<(), E> {
    let mut pending: Vec<String> = Vec::new();
    let mut guard = 0;
    let mut n = 0usize;
    let mut emit = |l: String, meta: *const FuncMeta, n: &mut usize| -> Result<bool, E> {
        *n += 1;
        if *n <= skip { Ok(true) } else { f(TraceLine::new(l, meta)) }
    };
    if !fp.is_null() {
        let fr = unsafe { &*fp };
        if fr.meta.is_null() && is_internal(fr.data, INT_ME) && matches!(sym_str(rme(fr.data).name), "raise" | "fail" | "const_missing") {
            fp = fr.prev;
        }
    }
    while !fp.is_null() && guard < 100_000 {
        let fr = unsafe { &*fp };
        let prev = fr.prev;
        if !bt_hidden(fr) {
            if builtin_frame(fr.meta) {
                pending.push(frame_label(fr));
            } else {
                let loc = format!("{}:{}", meta_file(fr.meta), fr.line as i32);
                for b in std::mem::take(&mut pending) {
                    if !emit(format!("{}:in '{}'", loc, b), fr.meta, &mut n)? {
                        return Ok(());
                    }
                }
                if !emit(format!("{}:in '{}'", loc, frame_label(fr)), fr.meta, &mut n)? {
                    return Ok(());
                }
            }
        }
        fp = prev;
        guard += 1;
    }
    for b in pending {
        if !emit(format!("<internal>:in '{}'", b), std::ptr::null(), &mut n)? {
            return Ok(());
        }
    }
    Ok(())
}
/// Builtin frames CRuby never shows in backtraces: `Kernel#send`,
/// `BasicObject#__send__`, `Proc#call` (and its aliases `yield`/`===`).
fn bt_hidden(fr: &Frame) -> bool {
    if !fr.meta.is_null() {
        return false;
    }
    // a synthetic frame without method entry (string class_eval/instance_eval's lexical
    // scope frame, core kernel.rs eval_string_in): was shown as "in '?'" (compat4)
    if !is_internal(fr.data, INT_ME) {
        return true;
    }
    let m = rme(fr.data);
    match sym_str(m.name) {
        "send" | "__send__" => true,
        "call" | "yield" | "===" => m.owner == vm().c.proc_,
        _ => false,
    }
}
fn eager_bt() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("JDRUBY_EAGER_BT").is_some_and(|v| v != "0"))
}
/// Raw backtrace object (`Kind::Internal`/`INT_BTRAW`): header, `len: u64`,
/// then `len` frame records of `BT_WORDS` words: `[meta, line | tag << 32 |
/// depth << 33, me, home_meta]`. `me` (word 2) is the only Value (a method
/// entry or nil, traced by obj.rs `tr_internal`): blocks keep their home's
/// labels, not the Proc, so an exception does not keep closures alive.
/// Stored in `IV_BT` until the backtrace is first read (`bt_materialize`).
pub const BT_WORDS: usize = 4;
pub const BT_DATA_OFFSET: usize = 24;
pub fn bt_capture(f: *mut Frame) -> Value {
    let skip_raise = |f: *mut Frame| -> *mut Frame {
        if !f.is_null() {
            let fr = unsafe { &*f };
            if fr.meta.is_null() && is_internal(fr.data, INT_ME) && matches!(sym_str(rme(fr.data).name), "raise" | "fail" | "const_missing") {
                return fr.prev;
            }
        }
        f
    };
    let f = skip_raise(f);
    let mut n = 0usize;
    let mut p = f;
    let mut guard = 0;
    while !p.is_null() && guard < 100_000 {
        if !bt_hidden(unsafe { &*p }) {
            n += 1;
        }
        guard += 1;
        p = unsafe { (*p).prev };
    }
    // the frames root every Value copied below; nothing allocates after this
    let v = alloc_raw(BT_DATA_OFFSET + 8 * BT_WORDS * n, Kind::Internal, Value::FALSE);
    set_kbits(v, INT_BTRAW);
    let w = unsafe { (v.as_ptr() as *mut u8).add(16) as *mut u64 };
    unsafe { *w = n as u64 };
    let d = unsafe { (v.as_ptr() as *mut u8).add(BT_DATA_OFFSET) as *mut u64 };
    let mut p = f;
    for i in 0..n {
        while bt_hidden(unsafe { &*p }) {
            p = unsafe { (*p).prev };
        }
        let fr = unsafe { &*p };
        let rec = bt_rec_eval(fr, 0);
        unsafe { std::ptr::copy_nonoverlapping(rec.as_ptr(), d.add(i * BT_WORDS), BT_WORDS) };
        p = fr.prev;
    }
    remember_obj(v);
    v
}
/// Frame record; eval'ed code is labelled like the code that called eval (CRuby: the
/// eval iseq inherits its parent's label): word 3 = that frame's meta, or its block
/// home fields (compat4).
fn bt_rec_eval(fr: &Frame, depth: u32) -> [u64; BT_WORDS] {
    let mut rec = bt_rec(fr);
    if depth < 16 && !fr.meta.is_null() && unsafe { (*fr.meta).kind } == FuncKind::Eval {
        if let Some(c) = eval_caller(fr) {
            let r2 = bt_rec_eval(c, depth + 1);
            if r2[1] >> 32 & 1 != 0 {
                rec[1] |= r2[1] & !0xffff_ffff;
                rec[2] = r2[2];
                rec[3] = r2[3];
            } else if r2[3] != 0 {
                // the caller is itself relabelled eval code
                rec[2] = r2[2];
                rec[3] = r2[3];
            } else {
                rec[2] = r2[2];
                rec[3] = r2[0];
            }
        }
    }
    rec
}
/// Frame record without the eval relabelling (see `bt_capture`).
fn bt_rec(fr: &Frame) -> [u64; BT_WORDS] {
    let mut rec = [fr.meta as u64, fr.line as u64, Value::NIL.0, 0u64];
    let is_block = !fr.meta.is_null() && matches!(unsafe { (*fr.meta).kind }, FuncKind::Block | FuncKind::Lambda);
    if is_block && is_proc(fr.data) {
        let pr = rproc(fr.data);
        rec[1] |= 1 << 32 | (pr.depth as u64) << 33;
        rec[2] = if is_internal(pr.home_me, INT_ME) { pr.home_me.0 } else { Value::NIL.0 };
        rec[3] = pr.home_meta as u64;
    } else if is_internal(fr.data, INT_ME) {
        rec[2] = fr.data.0;
    }
    rec
}
/// The Ruby-level frame that called eval/instance_eval/class_eval for the eval frame
/// `fr`: the first frame after it with code (builtin frames such as Kernel#eval skipped).
fn eval_caller(fr: &Frame) -> Option<&'static Frame> {
    let mut p = fr.prev;
    let mut guard = 0;
    while !p.is_null() && guard < 64 {
        let f = unsafe { &*p };
        if !f.meta.is_null() {
            return Some(f);
        }
        p = f.prev;
        guard += 1;
    }
    None
}
/// Label of a raw frame record (same rules as `frame_label`).
fn bt_label(r: &[u64]) -> String {
    let meta = r[0] as *const FuncMeta;
    let me = Value(r[2]);
    if r[1] >> 32 & 1 != 0 {
        let h = home_label(r[3] as *const FuncMeta, me);
        let depth = r[1] >> 33;
        return if depth > 1 { format!("block ({} levels) in {}", depth, h) } else { format!("block in {}", h) };
    }
    if meta.is_null() {
        return if is_internal(me, INT_ME) { me_label(me) } else { "?".into() };
    }
    match unsafe { (*meta).kind } {
        FuncKind::Method => {
            if is_internal(me, INT_ME) { me_label(me) } else { meta_name(meta) }
        }
        FuncKind::Block | FuncKind::Lambda => format!("block in {}", meta_name(meta)),
        FuncKind::Eval if r[3] != 0 => bt_label(&[r[3], 0, r[2], 0]),
        _ => {
            let n = meta_name(meta);
            if n.is_empty() { "<main>".into() } else { n }
        }
    }
}
/// Lines of a raw backtrace (same output as `backtrace_from`).
pub fn bt_lines(raw: Value) -> Vec<String> {
    bt_records(raw).into_iter().map(|l| l.line).collect()
}
fn bt_records(raw: Value) -> Vec<TraceLine> {
    let n = unsafe { *((raw.as_ptr() as *const u8).add(16) as *const u64) } as usize;
    let d = unsafe { std::slice::from_raw_parts((raw.as_ptr() as *const u8).add(BT_DATA_OFFSET) as *const u64, n * BT_WORDS) };
    let mut out = Vec::with_capacity(n);
    let mut pending: Vec<String> = Vec::new();
    for r in d.chunks_exact(BT_WORDS) {
        if builtin_frame(r[0] as *const FuncMeta) {
            pending.push(bt_label(r));
        } else {
            let meta = r[0] as *const FuncMeta;
            let loc = format!("{}:{}", meta_file(meta), r[1] as i32);
            for b in pending.drain(..) {
                out.push(TraceLine::new(format!("{}:in '{}'", loc, b), meta));
            }
            out.push(TraceLine::new(format!("{}:in '{}'", loc, bt_label(r)), meta));
        }
    }
    for b in pending {
        out.push(TraceLine::new(format!("<internal>:in '{}'", b), std::ptr::null()));
    }
    out
}
// Keep the eval marker off the interned line text shared by Locations.
// Only the lazily materialized exception strings need to carry it until
// Exception#backtrace_locations is first read.
pub fn evaluated_line_key() -> Value {
    static KEY: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    *KEY.get_or_init(|| intern("__eval_source"))
}
fn trace_strings(lines: Vec<TraceLine>) -> Value {
    let _g = root_scope();
    let a = root(ary_new(Vec::with_capacity(lines.len())));
    for line in lines {
        let s = str_from(line.line);
        ary_push(a, s);
        if line.evaluated {
            ivar_set_raw(s, evaluated_line_key(), Value::TRUE);
        }
    }
    a
}
/// `IV_BT` value `bt` of `exc` as read by Ruby: a raw record becomes the
/// Array of Strings (stored back, so it is built once).
pub fn bt_materialize(exc: Value, bt: Value) -> Value {
    if !is_internal(bt, INT_BTRAW) {
        return bt;
    }
    let _g = root_scope();
    root_all(&[exc, bt]);
    let a = trace_strings(bt_records(bt));
    ivar_set_raw(exc, sym::IV_BT, a);
    a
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
fn unexpected_return(th: &mut Thread, val: Value) -> Exc {
    let e = exc_new(vm().c.local_jump_error, "unexpected return");
    ivar_set_raw(e, sym::IV_REASON, intern("return"));
    ivar_set_raw(e, sym::IV_VALUE, val);
    raise_value(th, e)
}
fn active_lambda(th: &Thread, lambda: Value) -> bool {
    let mut f = th.head.frame;
    while let Some(frame) = unsafe { f.as_ref() } {
        if frame.data == lambda {
            return true;
        }
        f = frame.prev;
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
        if crate::call::blk_id(unsafe { (*f).blk }) == crate::call::blk_id(blk) {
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
                if !frame_live(th, p.creator) || !block_receiver_live(th, p.creator, data) || unsafe { crate::call::blk_id((*p.creator).data) != crate::call::blk_id(p.creator_data) || ((*p.creator).env != p.creator_env && crate::call::env_live((*p.creator).env) != p.creator_env) } {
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
                if !active_lambda(th, p.home_lambda) {
                    return unexpected_return(th, val);
                }
                (std::ptr::null_mut(), p.home_lambda)
            } else {
                if !p.home.is_null() && !frame_live(th, p.home) {
                    return unexpected_return(th, val);
                }
                let home = unsafe { p.home.as_ref() };
                let home_kind = home.and_then(|h| unsafe { h.meta.as_ref() }).map(|m| m.kind);
                // A return in string eval leaves the method where its
                // binding was created, with the same liveness rules as a Proc.
                let eval = !fr.is_null() && !unsafe { (*fr).meta }.is_null() && unsafe { (*(*fr).meta).kind } == FuncKind::Eval;
                let top = eval && home_kind == Some(FuncKind::Top) && binding_payload(p.extra).is_some_and(|b| b.top_level_return && b.svar == p.home);
                if home_kind == Some(FuncKind::ClassBody) || eval && !top && (home_kind != Some(FuncKind::Method) || frame_me(p.home) != p.home_me) {
                    return unexpected_return(th, val);
                }
                (p.home, Value::NIL)
            }
        }
        (THROW_RETURN, None) if !fr.is_null() => {
            // An explicit return from a singleton class body is legal and
            // exits the enclosing method. Other class bodies reject it.
            let mut parent = unsafe { (*fr).prev };
            while let Some(f) = unsafe { parent.as_ref() } {
                if !f.meta.is_null() && unsafe { (*f.meta).kind } != FuncKind::ClassBody {
                    break;
                }
                parent = f.prev;
            }
            let Some(f) = (unsafe { parent.as_ref() }) else {
                return unexpected_return(th, val);
            };
            if is_proc(f.data) {
                return do_throw(th, parent, kind, val);
            }
            (parent, Value::NIL)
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
/// Write the caller frames in display order. The first location is part
/// of the message. CRuby abbreviates only when at least two frames would
/// be omitted, and always retains the complete Exception#backtrace.
pub fn append_backtrace(out: &mut String, lines: &[String], bottom: bool) {
    let rest = lines.get(1..).unwrap_or_default();
    let limit = backtrace_limit();
    let shown = if limit >= 0 && rest.len() > limit as usize + 1 { limit as usize } else { rest.len() };
    if bottom {
        let w = lines.len().to_string().len();
        for (i, l) in rest.iter().enumerate().rev().take(shown) {
            out.push_str(&format!("\t{:>w$}: from {}\n", i + 1, l, w = w));
        }
    } else {
        for l in &rest[..shown] {
            out.push_str(&format!("\tfrom {}\n", l));
        }
    }
    if shown < rest.len() {
        out.push_str(&format!("\t ... {} levels...\n", rest.len() - shown));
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
    append_backtrace(&mut out, &lines, false);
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
