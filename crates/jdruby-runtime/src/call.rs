//! Method dispatch (inline caches, visibility, method_missing), invocation of
//! method entries and procs, `super`, `yield`, proc creation, and the Rust
//! calling helpers (`call`, `call_blk`, `yield_`...) builtins use.
use crate::*;


/// Code pointer published in `CallCache.words[3]` for direct calls from
/// compiled code: specialised trampolines for attribute accessors.
fn direct_fn(me: Value) -> JdFn {
    let m = rme(me);
    match m.kind {
        MeKind::AttrReader => attr_reader_tramp,
        MeKind::AttrWriter => attr_writer_tramp,
        _ => m.func,
    }
}
unsafe extern "C" fn attr_reader_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    if argc == 0 && self_.is_heap() {
        let m = rme(data);
        return ivar_get_cached(self_, m.extra, &mut m.ic);
    }
    builtin_tramp(th, self_, argc, argv, blk, data)
}
unsafe extern "C" fn attr_writer_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    if argc == 1 && self_.is_heap() && !hdr(self_).is_frozen() && kind_of_heap(self_) != Kind::Internal as u8 {
        let m = rme(data);
        let v = *argv;
        ivar_set_cached(self_, m.extra, v, &mut m.ic);
        return v;
    }
    builtin_tramp(th, self_, argc, argv, blk, data)
}
/// Native method trampoline stored in `RMe::func` for builtins.
pub unsafe extern "C" fn builtin_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let th = Thread::from_head(th);
    let args = if argc == 0 { &[][..] } else { std::slice::from_raw_parts(argv, argc) };
    let kw = th.kw;
    unr(invoke(th, self_, data, args, blk, kw))
}

#[inline(always)]
fn stack_ok(th: &Thread) -> bool {
    let x = 0u8;
    let sp = &x as *const u8 as usize;
    sp > th.stack_limit || th.stack_limit - sp > (64 << 20)
}
#[cold]
fn stack_overflow(th: &mut Thread) -> Exc {
    th.stack_limit = th.stack_limit.saturating_sub(256 << 10);
    let e = exc_new(vm().c.system_stack_error, "stack level too deep");
    let r = raise_value(th, e);
    th.stack_limit += 256 << 10;
    r
}

fn arity_ok(arity: i32, n: usize) -> bool {
    if arity >= 0 { n == arity as usize } else { n + 1 >= (-arity) as usize }
}
#[cold]
fn builtin_arity_error(th: &mut Thread, arity: i32, n: usize) -> Exc {
    if arity >= 0 {
        raise_argc(th, n, arity as usize, arity as isize)
    } else {
        raise_argc(th, n, (-arity - 1) as usize, -1)
    }
}

// ---- ruby2_keywords ------------------------------------------------------------
/// Header bit: on a Hash, "ruby2_keywords hash" (passed as keywords to a
/// ruby2_keywords method); on a method entry or Proc, "ruby2_keywords on".
pub const FL_RUBY2_KW: u64 = 1 << 20;
pub fn r2k_flagged(v: Value) -> bool {
    v.is_heap() && hdr(v).flags & FL_RUBY2_KW != 0
}
pub fn r2k_set(v: Value, on: bool) {
    if on { hdr(v).flags |= FL_RUBY2_KW } else { hdr(v).flags &= !FL_RUBY2_KW }
}
pub fn is_r2k_hash(v: Value) -> bool {
    is_hash(v) && r2k_flagged(v)
}
/// Copy of Hash `h` with the ruby2_keywords flag set to `on` (`h` must be
/// reachable by the caller; the allocation may collect).
pub fn hash_dup_r2k(h: Value, on: bool) -> Value {
    let d = hash_with_capacity(hash_len(h));
    hash_copy_into(d, h);
    r2k_set(d, on);
    d
}
/// ruby2_keywords flags the function's metadata too (CRuby: the iseq), so
/// aliases and dup/clone copies made before or after the call share it.
static R2K_META: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
static R2K_ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn target_meta(v: Value) -> *const FuncMeta {
    if is_proc(v) {
        rproc(v).meta
    } else {
        let m = rme(v);
        match m.kind {
            MeKind::Compiled => m.meta,
            MeKind::Bmethod if is_proc(m.extra) => rproc(m.extra).meta,
            _ => std::ptr::null(),
        }
    }
}
/// Turns ruby2_keywords on for method entry or Proc `v`.
pub fn r2k_enable(v: Value) {
    r2k_set(v, true);
    let meta = target_meta(v);
    if !meta.is_null() {
        let mut g = R2K_META.lock().unwrap();
        if !g.contains(&(meta as usize)) {
            g.push(meta as usize);
        }
        R2K_ANY.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
fn r2k_on(v: Value) -> bool {
    if r2k_flagged(v) {
        return true;
    }
    if !R2K_ANY.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let meta = target_meta(v);
    !meta.is_null() && R2K_META.lock().unwrap().contains(&(meta as usize))
}
/// Keywords passed to a ruby2_keywords callee become a flagged positional
/// Hash: returns the new argument list (None when nothing changes).
fn r2k_mark(args: &[Value], kw: bool, target: Value) -> Option<Vec<Value>> {
    if !kw || !r2k_on(target) {
        return None;
    }
    match args.last() {
        Some(&h) if is_hash(h) => {
            let mut v = args.to_vec();
            let d = hash_dup_r2k(h, true);
            *v.last_mut().unwrap() = d;
            Some(v)
        }
        _ => None,
    }
}
/// A splat whose last element is a flagged Hash passes it as keywords again
/// (as an unflagged copy, so the flag does not propagate).
fn r2k_splat(v: &mut [Value], flags: u64) -> u64 {
    if flags & CALL_KWARGS == 0 {
        if let Some(h) = v.last_mut() {
            if is_r2k_hash(*h) {
                *h = hash_dup_r2k(*h, false);
                return flags | CALL_KWARGS;
            }
        }
    }
    flags
}

/// Builtin call while `:c_call`/`:c_return` are traced (`fr` is pushed).
#[cold]
#[inline(never)]
fn invoke_builtin_traced(th: &mut Thread, fr: *mut Frame, recv: Value, args: &[Value], blk: Value, rfn: RFn, kw: bool) -> R {
    let prev = unsafe { (*fr).prev };
    if let Err(e) = trace_fire(th, trace_ev::C_CALL, fr, Value::NIL) {
        th.head.frame = prev;
        return Err(e);
    }
    th.kw = kw;
    let r = in_rust(th, |th| rfn(th, recv, args, blk));
    let rv = match &r {
        Ok(v) => *v,
        Err(_) => Value::NIL,
    };
    let t = trace_fire(th, trace_ev::C_RETURN, fr, rv);
    th.head.frame = prev;
    t?;
    r
}

/// Calls method entry `me` on `recv`.
pub fn invoke(th: &mut Thread, recv: Value, me: Value, args: &[Value], blk: Value, kw: bool) -> R {
    if let Some(v) = r2k_mark(args, kw, me) {
        let _g = root_scope();
        root_all(&v);
        return invoke(th, recv, me, &v, blk, false);
    }
    if !stack_ok(th) {
        return Err(stack_overflow(th));
    }
    let m = rme(me);
    match m.kind {
        MeKind::Compiled => {
            th.kw = kw;
            let f = m.func;
            let r = in_compiled(th, |th| unsafe { f(th.head_ptr(), recv, args.len(), args.as_ptr(), blk, me) });
            if r.is_undef() {
                crate::exc::fix_dead_break(th);
            }
            chk(r)
        }
        MeKind::Builtin => {
            if m.arity != -1 && !arity_ok(m.arity, args.len()) {
                return Err(builtin_arity_error(th, m.arity, args.len()));
            }
            let mut fr = Frame {
                prev: th.head.frame,
                self_: recv,
                data: me,
                blk,
                env: Value::NIL,
                meta: std::ptr::null(),
                line: 0,
                flags: 0,
                specials: Value::NIL,
            };
            th.head.frame = &mut fr;
            th.kw = kw;
            let rfn = m.rfn.unwrap();
            if trace_on(trace_ev::C_CALL | trace_ev::C_RETURN) {
                return invoke_builtin_traced(th, &mut fr, recv, args, blk, rfn, kw);
            }
            let r = in_rust(th, |th| rfn(th, recv, args, blk));
            th.head.frame = fr.prev;
            r
        }
        MeKind::AttrReader => {
            if !args.is_empty() {
                return Err(raise_argc(th, args.len(), 0, 0));
            }
            if !recv.is_heap() {
                return Ok(Value::NIL);
            }
            Ok(ivar_get_cached(recv, m.extra, &mut m.ic))
        }
        MeKind::AttrWriter => {
            if args.len() != 1 {
                return Err(raise_argc(th, args.len(), 1, 1));
            }
            if !recv.is_heap() || is_frozen(recv) || kind_of_heap(recv) == Kind::Internal as u8 {
                ivar_set(th, recv, m.extra, args[0])?;
            } else {
                ivar_set_cached(recv, m.extra, args[0], &mut m.ic);
            }
            Ok(args[0])
        }
        MeKind::Bmethod => {
            // the body is a dedicated copy (define_method): give it the
            // method entry so explicit `super` inside it resolves
            let p = m.extra;
            // define_method bodies check arity like lambdas (the block code
            // itself is lenient)
            if !kw && m.arity >= 0 && args.len() != m.arity as usize && is_proc(p) && rproc(p).native.is_none() {
                return Err(builtin_arity_error(th, m.arity, args.len()));
            }
            if is_proc(p) && rproc(p).home_me != me {
                rproc(p).home_me = me;
                wb(p, me);
            }
            call_proc_full(th, p, recv, args, blk, kw, me)
        }
        MeKind::Undef => Err(raise_no_method(th, recv, m.name, false, None)),
    }
}

/// Caller `self` for protected checks.
fn caller_self(th: &Thread) -> Value {
    let f = th.head.frame;
    if f.is_null() { vm().main_obj } else { unsafe { (*f).self_ } }
}

/// Full dispatch: lookup (with optional inline cache), visibility,
/// method_missing. `flags` are `CALL_*` (SPLAT/BLOCK_PASS already resolved).
pub fn dispatch(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, flags: u64, cache: *mut CallCache) -> R {
    let cls = class_of(recv);
    let serial = vm().method_serial;
    let kw = flags & CALL_KWARGS != 0;
    // lexical refinements of the calling scope: such sites never fill the cache, so
    // compiled direct calls and cached lookups only ever see unrefined results
    let refs = if refinements_on() { site_refs(th) } else { Value::NIL };
    if !cache.is_null() && refs.is_nil() {
        let cc = unsafe { &mut *cache };
        if cc.words[0] == cls.0 && cc.words[1] == serial {
            return invoke(th, recv, Value(cc.words[2]), args, blk, kw);
        }
    }
    let found = if refs.is_nil() { find_method(cls, name) } else { find_method_refined(cls, name, refs) };
    let cache = if refs.is_nil() { cache } else { std::ptr::null_mut() };
    let me = match found {
        Some(m) => m,
        None => return method_missing(th, recv, name, args, blk, flags, None),
    };
    let visi = rme(me).visi;
    match visi {
        Visi::Public => {}
        Visi::Private => {
            if flags & CALL_FCALL == 0 && !(flags & CALL_ASSIGN != 0 && recv == caller_self(th)) {
                return method_missing(th, recv, name, args, blk, flags, Some(Visi::Private));
            }
        }
        Visi::Protected => {
            if flags & CALL_FCALL == 0 {
                let owner = real_class(rme(me).owner);
                if !is_a(caller_self(th), owner) {
                    return method_missing(th, recv, name, args, blk, flags, Some(Visi::Protected));
                }
            }
        }
    }
    if !cache.is_null() && visi != Visi::Protected {
        let cc = unsafe { &mut *cache };
        cc.words = [cls.0, serial, me.0, direct_fn(me) as usize as u64];
    }
    invoke(th, recv, me, args, blk, kw)
}

/// Builtin frames with this flag (send/__send__/public_send ...) let the dispatch
/// they perform see the refinements of their caller's scope.
pub const FRAME_REFINE_CALLER: u32 = 1 << 31;
/// Refinements active at the current call site: the innermost Ruby frame's cref
/// (nil for calls made by builtins, which do not see refinements).
pub fn site_refs(th: &Thread) -> Value {
    let mut f = th.head.frame;
    unsafe {
        while !f.is_null() && (*f).meta.is_null() {
            if (*f).flags & FRAME_REFINE_CALLER == 0 {
                return Value::NIL;
            }
            f = (*f).prev;
        }
    }
    if f.is_null() {
        return Value::NIL;
    }
    cref_refs(cref_of(f))
}
/// Refinements active in the scope of frame `fr` (nil when none).
pub fn frame_refs(fr: *mut Frame) -> Value {
    if !refinements_on() || fr.is_null() {
        return Value::NIL;
    }
    cref_refs(cref_of(fr))
}

pub fn method_missing(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, flags: u64, visi: Option<Visi>) -> R {
    let mm = find_method(class_of(recv), sym::METHOD_MISSING);
    match mm {
        Some(m) if rme(m).owner != vm().c.basic_object => {
            let mut a = Vec::with_capacity(args.len() + 1);
            a.push(name);
            a.extend_from_slice(args);
            invoke(th, recv, m, &a, blk, flags & CALL_KWARGS != 0)
        }
        _ => Err(raise_no_method_args(th, recv, name, flags & CALL_VCALL != 0, visi, args)),
    }
}

/// Expands `CALL_SPLAT` and `CALL_BLOCK_PASS`, then dispatches.
pub fn send_flags(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, flags: u64, cache: *mut CallCache) -> R {
    let blk = if flags & CALL_BLOCK_PASS != 0 { to_block(th, blk)? } else { blk };
    if flags & CALL_SPLAT != 0 && !args.is_empty() && is_array(args[0]) {
        let mut v: Vec<Value> = ary_ref(args[0]).clone();
        v.extend_from_slice(&args[1..]);
        // the elements live only in `v` if the callee mutates the array
        let _g = root_scope();
        root_all(&v);
        let flags = r2k_splat(&mut v, flags);
        root_all(&v);
        let flags = fix_kw_flag(&v, flags);
        let (a, flags) = strip_empty_kw(&v, flags);
        return dispatch(th, recv, name, a, blk, flags & !(CALL_SPLAT | CALL_BLOCK_PASS), cache);
    }
    let flags = fix_kw_flag(args, flags);
    let (a, flags) = strip_empty_kw(args, flags);
    dispatch(th, recv, name, a, blk, flags & !(CALL_SPLAT | CALL_BLOCK_PASS), cache)
}
/// A `**h` that turned out empty passes no keywords at all.
fn fix_kw_flag(args: &[Value], flags: u64) -> u64 {
    if flags & CALL_KWARGS != 0 {
        match args.last() {
            Some(&h) if is_hash(h) => flags,
            _ => flags & !CALL_KWARGS,
        }
    } else {
        flags
    }
}
fn strip_empty_kw(args: &[Value], flags: u64) -> (&[Value], u64) {
    if flags & CALL_KWARGS != 0 {
        if let Some(&h) = args.last() {
            if is_hash(h) && hash_len(h) == 0 {
                return (&args[..args.len() - 1], flags & !CALL_KWARGS);
            }
        }
    }
    (args, flags)
}

/// `&expr` → Proc (or nil).
pub fn to_block(th: &mut Thread, b: Value) -> R {
    if b.is_nil() || is_proc(b) {
        return Ok(b);
    }
    if b.is_static_sym() {
        if refinements_on() {
            let refs = site_refs(th);
            if !refs.is_nil() {
                return Ok(native_proc(sym_proc_call_refined, ary_new(vec![b, refs]), -2, true));
            }
        }
        return Ok(sym_to_proc(b));
    }
    let refined_to_proc = refinements_on() && {
        let refs = site_refs(th);
        !refs.is_nil() && find_method_refined(class_of(b), sym::TO_PROC, refs).is_some()
    };
    let p = match if refined_to_proc { Some(call(th, b, sym::TO_PROC, &[])?) } else { call_opt(th, b, sym::TO_PROC, &[])? } {
        Some(p) => p,
        None => return Err(th.type_error(format!("wrong argument type {} (expected Proc)", class_name(obj_class(b))))),
    };
    if !is_proc(p) {
        let c = class_name(obj_class(b));
        return Err(th.type_error(format!("can't convert {} to Proc ({}#to_proc gives {})", c, c, class_name(obj_class(p)))));
    }
    Ok(p)
}
fn sym_proc_call(th: &mut Thread, p: Value, args: &[Value], blk: Value) -> R {
    if args.is_empty() {
        return Err(th.arg_error("no receiver given"));
    }
    let name = rproc(p).extra;
    dispatch(th, args[0], name, &args[1..], blk, 0, std::ptr::null_mut())
}
/// `&:sym` at a call site with active refinements: extra = [sym, refs].
fn sym_proc_call_refined(th: &mut Thread, p: Value, args: &[Value], blk: Value) -> R {
    if args.is_empty() {
        return Err(th.arg_error("no receiver given"));
    }
    let x = ary_ref(rproc(p).extra);
    let (name, refs) = (x[0], x[1]);
    let me = match find_method_refined(class_of(args[0]), name, refs) {
        Some(m) if rme(m).visi == Visi::Public => m,
        _ => return dispatch(th, args[0], name, &args[1..], blk, 0, std::ptr::null_mut()),
    };
    invoke(th, args[0], me, &args[1..], blk, false)
}
pub fn sym_to_proc(s: Value) -> Value {
    native_proc(sym_proc_call, s, -2, true)
}

// ---- Rust-side calling helpers ------------------------------------------------
/// `recv.name(*args)` ignoring visibility (like `rb_funcall`).
pub fn call(th: &mut Thread, recv: Value, name: Value, args: &[Value]) -> R {
    dispatch(th, recv, name, args, Value::NIL, CALL_FCALL, std::ptr::null_mut())
}
pub fn call_blk(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value) -> R {
    dispatch(th, recv, name, args, blk, CALL_FCALL, std::ptr::null_mut())
}
pub fn call_kw(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, kw: bool) -> R {
    let f = if kw { CALL_FCALL | CALL_KWARGS } else { CALL_FCALL };
    let (args, f) = strip_empty_kw(args, f);
    dispatch(th, recv, name, args, blk, f, std::ptr::null_mut())
}
/// Public call (`public_send`).
pub fn call_public(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, kw: bool) -> R {
    let f = if kw { CALL_KWARGS } else { 0 };
    let (args, f) = strip_empty_kw(args, f);
    dispatch(th, recv, name, args, blk, f, std::ptr::null_mut())
}
pub fn call_str(th: &mut Thread, recv: Value, name: &str, args: &[Value]) -> R {
    call(th, recv, intern(name), args)
}
/// Calls `name` only if `recv` responds to it (incl. respond_to_missing?).
pub fn call_opt(th: &mut Thread, recv: Value, name: Value, args: &[Value]) -> R<Option<Value>> {
    if find_method(class_of(recv), name).is_some() {
        return call(th, recv, name, args).map(Some);
    }
    // CRuby rb_check_funcall: a redefined respond_to? decides; true -> the call goes
    // through method_missing
    if let Some(m) = find_method(class_of(recv), intern("respond_to?")) {
        if rme(m).owner != vm().c.kernel && rme(m).owner != vm().c.basic_object && rme(m).owner != vm().c.object {
            return if call(th, recv, intern("respond_to?"), &[name, Value::TRUE])?.truthy() { call(th, recv, name, args).map(Some) } else { Ok(None) };
        }
    }
    if let Some(m) = find_method(class_of(recv), sym::RESPOND_TO_MISSING) {
        if rme(m).owner != vm().c.kernel && rme(m).owner != vm().c.basic_object && call(th, recv, sym::RESPOND_TO_MISSING, &[name, Value::TRUE])?.truthy() {
            return call(th, recv, name, args).map(Some);
        }
    }
    Ok(None)
}
/// Equality via `==` with fast paths.
pub fn rb_eq(th: &mut Thread, a: Value, b: Value) -> R<bool> {
    if a == b {
        return Ok(true);
    }
    if a.is_fixnum() && b.is_fixnum() || a.is_static_sym() && b.is_static_sym() {
        return Ok(false);
    }
    if is_string(a) && is_string(b) && class_of(a) == vm().c.string {
        return Ok(rstr(a).s == rstr(b).s);
    }
    Ok(call(th, a, sym::EQ, &[b])?.truthy())
}
pub fn rb_eqq(th: &mut Thread, a: Value, b: Value) -> R<bool> {
    if a == b && !is_float(a) {
        return Ok(true);
    }
    Ok(call(th, a, sym::EQQ, &[b])?.truthy())
}
/// `inspect` as a Rust string.
pub fn inspect_str(th: &mut Thread, v: Value) -> R<String> {
    let s = call(th, v, sym::INSPECT, &[])?;
    // rb_inspect = rb_obj_as_string(obj.inspect): a non-String result goes through #to_s
    let s = to_s(th, s)?;
    Ok(str_lossy(s))
}
pub fn inspect_bytes(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    let s = call(th, v, sym::INSPECT, &[])?;
    let s = to_s(th, s)?;
    Ok(rstr(s).s.clone())
}
/// `to_s` (as a String value; falls back to the default when `to_s` is weird).
pub fn to_s(th: &mut Thread, v: Value) -> R {
    if is_string(v) {
        return Ok(v);
    }
    let s = call(th, v, sym::TO_S, &[])?;
    Ok(if is_string(s) { s } else { str_from(any_to_s(v)) })
}
pub fn to_s_string(th: &mut Thread, v: Value) -> R<String> {
    Ok(str_lossy(to_s(th, v)?))
}

// ---- conversions ------------------------------------------------------------------
/// `Integer`-ish argument to i64 (`NUM2LONG`).
pub fn expect_int(th: &mut Thread, v: Value) -> R<i64> {
    if v.is_fixnum() {
        return Ok(v.as_fixnum());
    }
    if is_float(v) {
        let f = float_val(v);
        if f.is_nan() || f.is_infinite() {
            return Err(th.raise(vm().c.float_domain_error, float_to_s(f)));
        }
        if f.abs() < 9.2e18 {
            return Ok(f as i64);
        }
        return Err(th.range_error(format!("float {} out of range of integer", float_to_s(f))));
    }
    if is_bignum(v) {
        return match int_to_i64(v) {
            Some(i) => Ok(i),
            None => Err(th.range_error("bignum too big to convert into 'long'")),
        };
    }
    if v.is_nil() {
        return Err(th.type_error("no implicit conversion from nil to integer"));
    }
    match call_opt(th, v, sym::TO_INT, &[])? {
        Some(i) if is_integer(i) => expect_int(th, i),
        Some(i) => {
            let c = class_name(obj_class(v));
            Err(th.type_error(format!("can't convert {} to Integer ({}#to_int gives {})", c, c, class_name(obj_class(i)))))
        }
        None => Err(raise_conv(th, v, "Integer")),
    }
}
pub fn expect_usize(th: &mut Thread, v: Value) -> R<usize> {
    let i = expect_int(th, v)?;
    if i < 0 {
        return Err(th.arg_error("negative argument"));
    }
    Ok(i as usize)
}
/// Integer value (fixnum or bignum) via `to_int`.
pub fn expect_integer(th: &mut Thread, v: Value) -> R {
    if is_integer(v) {
        return Ok(v);
    }
    if is_float(v) {
        return f64_to_int(float_val(v)).ok_or_else(|| th.raise(vm().c.float_domain_error, float_to_s(float_val(v))));
    }
    if v.is_nil() {
        return Err(th.type_error("no implicit conversion from nil to integer"));
    }
    match call_opt(th, v, sym::TO_INT, &[])? {
        Some(i) if is_integer(i) => Ok(i),
        _ => Err(raise_conv(th, v, "Integer")),
    }
}
pub fn expect_f64(th: &mut Thread, v: Value) -> R<f64> {
    if let Some(f) = num_to_f64(v) {
        return Ok(f);
    }
    if v.is_nil() {
        return Err(th.type_error("can't convert nil into Float"));
    }
    if is_string(v) {
        return Err(th.type_error("no implicit conversion to float from string"));
    }
    match call_opt(th, v, sym::TO_F, &[])? {
        Some(f) if is_float(f) => Ok(float_val(f)),
        _ => Err(th.type_error(format!("can't convert {} into Float", class_name(obj_class(v))))),
    }
}
/// String via `to_str` (implicit conversion).
pub fn expect_str(th: &mut Thread, v: Value) -> R {
    if is_string(v) {
        return Ok(v);
    }
    match call_opt(th, v, sym::TO_STR, &[])? {
        Some(s) if is_string(s) => Ok(s),
        Some(s) => {
            let c = class_name(obj_class(v));
            Err(th.type_error(format!("can't convert {} to String ({}#to_str gives {})", c, c, class_name(obj_class(s)))))
        }
        None => Err(raise_conv(th, v, "String")),
    }
}
pub fn expect_string(th: &mut Thread, v: Value) -> R<String> {
    Ok(str_lossy(expect_str(th, v)?))
}
/// Symbol or String → Symbol (method names etc.).
pub fn expect_sym(th: &mut Thread, v: Value) -> R {
    if v.is_static_sym() {
        return Ok(v);
    }
    if is_string(v) {
        return Ok(intern_bytes(&rstr(v).s));
    }
    match call_opt(th, v, sym::TO_STR, &[])? {
        Some(s) if is_string(s) => Ok(intern_bytes(&rstr(s).s)),
        _ => {
            let ins = inspect_str(th, v)?;
            Err(th.type_error(format!("{} is not a symbol nor a string", ins)))
        }
    }
}
/// `to_ary` if available.
pub fn check_ary(th: &mut Thread, v: Value) -> R<Option<Value>> {
    if is_array(v) {
        return Ok(Some(v));
    }
    if !v.is_heap() {
        return Ok(None);
    }
    match call_opt(th, v, sym::TO_ARY, &[])? {
        Some(a) if is_array(a) => Ok(Some(a)),
        Some(a) if a.is_nil() => Ok(None),
        Some(_) => {
            let c = class_name(obj_class(v));
            Err(th.type_error(format!("can't convert {} to Array ({}#to_ary gives ...)", c, c)))
        }
        None => Ok(None),
    }
}
pub fn expect_ary(th: &mut Thread, v: Value) -> R {
    match check_ary(th, v)? {
        Some(a) => Ok(a),
        None => Err(raise_conv(th, v, "Array")),
    }
}
pub fn check_hash(th: &mut Thread, v: Value) -> R<Option<Value>> {
    if is_hash(v) {
        return Ok(Some(v));
    }
    if !v.is_heap() {
        return Ok(None);
    }
    match call_opt(th, v, sym::TO_HASH, &[])? {
        Some(h) if is_hash(h) => Ok(Some(h)),
        _ => Ok(None),
    }
}

/// `cls.new(*args, &blk)`.
pub fn alloc_instance(th: &mut Thread, cls: Value) -> R {
    match cdata(cls).alloc {
        Some(a) => a(th, cls),
        None => Err(th.type_error(format!("allocator undefined for {}", class_name(cls)))),
    }
}
pub fn new_instance(th: &mut Thread, cls: Value, args: &[Value], blk: Value, kw: bool) -> R {
    if cdata(cls).singleton {
        return Err(th.type_error("can't create instance of singleton class"));
    }
    let o = if cdata(cls).alloc == Some(alloc_object as AllocFn) {
        // plain object: held on the stack from here on, no temps entry
        let prev = std::mem::replace(&mut th.rooting, false);
        let o = new_object(cls);
        th.rooting = prev;
        o
    } else {
        alloc_instance(th, cls)?
    };
    if !o.is_heap() || hdr(o).class != cls {
        call_kw(th, o, sym::INITIALIZE, args, blk, kw)?;
        return Ok(o);
    }
    // `initialize` cached per class (invalidated by the method serial)
    let serial = vm().method_serial;
    let d = cdata(cls);
    let me = if d.init_serial == serial {
        d.init_me
    } else {
        let me = find_method(cls, sym::INITIALIZE).unwrap_or(Value::NIL);
        let d = cdata(cls);
        d.init_me = me;
        d.init_serial = serial;
        wb(cls, me);
        me
    };
    if me.is_nil() {
        call_kw(th, o, sym::INITIALIZE, args, blk, kw)?;
        return Ok(o);
    }
    let (args, f) = strip_empty_kw(args, if kw { CALL_KWARGS } else { 0 });
    let m = rme(me);
    if args.is_empty() && m.kind == MeKind::Builtin && m.owner == vm().c.basic_object {
        return Ok(o); // BasicObject#initialize: nothing to do
    }
    invoke(th, o, me, args, blk, f & CALL_KWARGS != 0)?;
    Ok(o)
}

// ---- procs ----------------------------------------------------------------------------
/// Lexical scope of a frame.
pub fn cref_of(fr: *mut Frame) -> Value {
    let mut f = fr;
    while !f.is_null() {
        let d = unsafe { (*f).data };
        if is_internal(d, INT_CREF) {
            return d;
        }
        if is_proc(d) && rproc(d).cref.truthy() {
            return rproc(d).cref;
        }
        if is_internal(d, INT_ME) && rme(d).cref.truthy() {
            return rme(d).cref;
        }
        if unsafe { !(*f).meta.is_null() } && !is_internal(d, INT_ME) {
            break;
        }
        f = unsafe { (*f).prev };
    }
    vm().top_cref
}
pub fn top_cref() -> Value {
    vm().top_cref
}
fn is_block_frame(fr: &Frame) -> bool {
    !fr.meta.is_null() && matches!(unsafe { (*fr.meta).kind }, FuncKind::Block | FuncKind::Lambda) && is_proc(fr.data)
}
/// Block of the method that lexically encloses `fr` (target of `yield`).
pub fn frame_block(fr: *mut Frame) -> Value {
    if fr.is_null() {
        return Value::NIL;
    }
    let f = unsafe { &*fr };
    if is_block_frame(f) { rproc(f.data).outer_blk } else { f.blk }
}
/// Method entry of the method lexically enclosing `fr`.
pub fn frame_me(fr: *mut Frame) -> Value {
    if fr.is_null() {
        return Value::NIL;
    }
    let f = unsafe { &*fr };
    if is_block_frame(f) {
        rproc(f.data).home_me
    } else if is_internal(f.data, INT_ME) {
        f.data
    } else {
        Value::NIL
    }
}

pub fn make_proc(fr: *mut Frame, code: JdFn, meta: *const FuncMeta, env: Value, lambda: bool) -> Value {
    let v = proc_alloc();
    let p = rproc(v);
    p.code = Some(code);
    p.meta = meta;
    p.env = env;
    p.lambda = lambda;
    p.cref = cref_of(fr);
    p.creator = fr;
    if fr.is_null() {
        p.self_ = vm().main_obj;
        p.depth = 1;
        return v;
    }
    let f = unsafe { &*fr };
    p.self_ = f.self_;
    p.creator_data = f.data;
    p.creator_env = f.env;
    if is_block_frame(f) {
        let parent = rproc(f.data);
        p.outer_blk = parent.outer_blk;
        p.home_me = parent.home_me;
        p.home_meta = parent.home_meta;
        p.depth = parent.depth + 1;
        if parent.lambda {
            p.home = fr;
            p.home_lambda = f.data;
        } else {
            p.home = parent.home;
            p.home_lambda = parent.home_lambda;
        }
    } else {
        p.outer_blk = f.blk;
        p.home = fr;
        p.home_me = if is_internal(f.data, INT_ME) { f.data } else { Value::NIL };
        p.home_meta = f.meta;
        p.depth = 1;
    }
    v
}
/// `data` for compiled eval code: a Proc-layout object whose env is the
/// binding's innermost env (`nil` = none), with `self_`, the lexical scope
/// `cref` (nil = the current frame's cref) and the home method/block of the
/// current frame, so `def`, constants and `yield` resolve like in the caller.
pub fn eval_data(th: &mut Thread, env: Value, self_: Value, cref: Value) -> Value {
    let fr = th.frame();
    let cref = if cref.is_nil() { cref_of(fr) } else { cref };
    let home_me = frame_me(fr);
    let outer_blk = frame_block(fr);
    let v = proc_alloc();
    let p = rproc(v);
    p.env = env;
    p.self_ = self_;
    p.cref = cref;
    p.home_me = home_me;
    p.outer_blk = outer_blk;
    p.creator = fr;
    p.home = fr;
    p.lambda = false;
    p.depth = 1;
    v
}
/// Copy of a proc (for `lambda(&b)`, `define_method`, `instance_exec` crefs).
pub fn proc_dup(src: Value) -> Value {
    let v = proc_alloc();
    unsafe {
        // copy everything after RBasic (header + ivars stay the new object's)
        let off = std::mem::size_of::<RBasic>();
        std::ptr::copy_nonoverlapping((src.as_ptr() as *const u8).add(off), (v.as_ptr() as *mut u8).add(off), std::mem::size_of::<RProc>() - off);
    }
    v
}
pub fn call_proc(th: &mut Thread, p: Value, args: &[Value], blk: Value) -> R {
    let s = rproc(p).self_;
    call_proc_full(th, p, s, args, blk, false, Value::NIL)
}
pub fn call_proc_kw(th: &mut Thread, p: Value, args: &[Value], blk: Value, kw: bool) -> R {
    let s = rproc(p).self_;
    call_proc_full(th, p, s, args, blk, kw, Value::NIL)
}
/// Calls proc `p` with `self_` (instance_exec / define_method override).
pub fn call_proc_full(th: &mut Thread, p: Value, self_: Value, args: &[Value], blk: Value, kw: bool, _me: Value) -> R {
    if !is_proc(p) {
        return call_kw(th, p, sym::CALL, args, blk, kw);
    }
    if !stack_ok(th) {
        return Err(stack_overflow(th));
    }
    if let Some(v) = r2k_mark(args, kw, p) {
        let _g = root_scope();
        root_all(&v);
        return call_proc_full(th, p, self_, &v, blk, false, _me);
    }
    let pr = rproc(p);
    if let Some(nf) = pr.native {
        th.kw = kw;
        return in_rust(th, |th| nf(th, p, args, blk));
    }
    let code = pr.code.unwrap();
    th.kw = kw;
    let r = in_compiled(th, |th| unsafe { code(th.head_ptr(), self_, args.len(), args.as_ptr(), blk, p) });
    if r.is_undef() {
        if let Some(t) = pending_throw(th) {
            if t.target_proc == p && (t.kind == THROW_RETURN || t.kind == THROW_BREAK) {
                let v = t.val;
                th.head.pending = Value::NIL;
                return Ok(v);
            }
            if t.kind == THROW_NEXT && t.target_proc.is_nil() {
                let v = t.val;
                th.head.pending = Value::NIL;
                return Ok(v);
            }
        }
        return Err(Exc);
    }
    Ok(r)
}
/// `yield *args` to `blk`; LocalJumpError when there is no block.
pub fn yield_(th: &mut Thread, blk: Value, args: &[Value]) -> R {
    if blk.is_nil() {
        return Err(th.raise(vm().c.local_jump_error, "no block given (yield)"));
    }
    call_proc(th, blk, args, Value::NIL)
}
pub fn yield1(th: &mut Thread, blk: Value, v: Value) -> R {
    yield_(th, blk, &[v])
}
/// Proc arity per Ruby rules.
pub fn proc_arity(p: Value) -> i32 {
    let pr = rproc(p);
    if pr.meta.is_null() {
        return pr.arity;
    }
    let ps = unsafe { &(*pr.meta).params };
    // CRuby rb_iseq_min_max_arity + rb_proc_arity
    let min = (ps.req + ps.post) as i32 + if ps.kw_required > 0 { 1 } else { 0 };
    let unlimited = ps.rest_slot >= 0;
    let max = (ps.req + ps.opt + ps.post) as i32 + if ps.kw_count > 0 || ps.kwrest_slot >= 0 { 1 } else { 0 };
    let exact = if pr.lambda { !unlimited && min == max } else { !unlimited };
    if exact { min } else { -(min + 1) }
}

// ---- super ------------------------------------------------------------------------
fn refined_super(cls: Value, refinement: Value, target: Value, name: Value) -> Option<Value> {
    let own = |m: Value| cdata(m).mtable.get(&name.0).copied();
    let ranc: Vec<Value> = ancestors(refinement).to_vec();
    for &m in ranc.iter().skip(1) {
        if let Some(me) = own(m) {
            return if rme(me).kind == MeKind::Undef { None } else { Some(me) };
        }
    }
    if let Some(me) = own(target) {
        return if rme(me).kind == MeKind::Undef { None } else { Some(me) };
    }
    if ancestors(cls).contains(&target) {
        find_method_after(cls, target, name)
    } else {
        find_method(target, name)
    }
}
pub fn super_call(th: &mut Thread, fr: *mut Frame, args: &[Value], blk: Value, flags: u64) -> R {
    let me = frame_me(fr);
    if !is_internal(me, INT_ME) {
        return Err(th.runtime_error("super called outside of method"));
    }
    let self_ = unsafe { (*fr).self_ };
    let name = rme(me).orig_name;
    // `super(&nil)` passes no block; only an absent block argument inherits
    let blk = if blk.is_nil() && flags & CALL_BLOCK_PASS == 0 { frame_block(fr) } else { blk };
    let blk = if flags & CALL_BLOCK_PASS != 0 { to_block(th, blk)? } else { blk };
    let owner = rme(me).owner;
    let (args_v, flags) = if flags & CALL_SPLAT != 0 && !args.is_empty() && is_array(args[0]) {
        let mut v = ary(args[0]).clone();
        v.extend_from_slice(&args[1..]);
        let _g = root_scope();
        root_all(&v);
        let f = r2k_splat(&mut v, flags);
        root_all(&v);
        let f = fix_kw_flag(&v, f);
        (v, f)
    } else {
        (args.to_vec(), fix_kw_flag(args, flags))
    };
    // splatted elements live only in this Vec if the callee mutates the array
    let _g = root_scope();
    root_all(&args_v);
    let (a, flags) = strip_empty_kw(&args_v, flags);
    let next = match refinement_target(owner) {
        // super in a refined method: the refinement's included modules, then the
        // refined class's own method, then its ancestors
        Some(t) => refined_super(class_of(self_), owner, t, name),
        None => find_method_after(class_of(self_), owner, name),
    };
    match next {
        Some(m) => invoke(th, self_, m, a, blk, flags & CALL_KWARGS != 0),
        None => {
            let mm = find_method(class_of(self_), sym::METHOD_MISSING);
            if let Some(m) = mm {
                if rme(m).owner != vm().c.basic_object {
                    let mut v = vec![name];
                    v.extend_from_slice(a);
                    return invoke(th, self_, m, &v, blk, flags & CALL_KWARGS != 0);
                }
            }
            let msg = format!("super: no superclass method '{}' for {}", sym_str(name), recv_desc(self_));
            let e = exc_new(vm().c.no_method_error, &msg);
            ivar_set_raw(e, sym::IV_NAME, name);
            ivar_set_raw(e, sym::IV_RECV, self_);
            Err(raise_value(th, e))
        }
    }
}

pub fn yield_frame(th: &mut Thread, fr: *mut Frame, args: &[Value], flags: u64) -> R {
    let blk = frame_block(fr);
    if blk.is_nil() {
        return Err(th.raise(vm().c.local_jump_error, "no block given (yield)"));
    }
    if flags & CALL_SPLAT != 0 && !args.is_empty() && is_array(args[0]) {
        let mut v = ary(args[0]).clone();
        v.extend_from_slice(&args[1..]);
        let _g = root_scope();
        root_all(&v);
        let f = r2k_splat(&mut v, flags);
        root_all(&v);
        let f = fix_kw_flag(&v, f);
        let (a, f) = strip_empty_kw(&v, f);
        return call_proc_kw(th, blk, a, Value::NIL, f & CALL_KWARGS != 0);
    }
    let (a, f) = strip_empty_kw(args, fix_kw_flag(args, flags));
    call_proc_kw(th, blk, a, Value::NIL, f & CALL_KWARGS != 0)
}

/// Identity `hash` (Kernel#hash) — exported so core can register it.
pub fn identity_hash(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    jdruby_gc::pin_permanent(s); // address-based: must not move
    Ok(Value::fixnum((crate::fx::mix(s.0) >> 2) as i64))
}

// ---- Rust closures as blocks ---------------------------------------------------------
type DynBlock<'a> = &'a mut dyn FnMut(&mut Thread, &[Value]) -> R;
fn closure_proc_call(th: &mut Thread, p: Value, args: &[Value], _blk: Value) -> R {
    let e = rproc(p).extra;
    if !e.is_fixnum() {
        return Err(th.raise(vm().c.local_jump_error, "block called after its iteration ended"));
    }
    let f = unsafe { &mut *((e.0 & !1) as *mut DynBlock) };
    // `iter_break` inside `f` targets the with_block whose closure runs
    th.iter_stack.push(p);
    let r = f(th, args);
    th.iter_stack.pop();
    r
}
/// Runs `body` with a block proc that calls the Rust closure `f`. The proc is
/// only valid during `body`. Inside `f`, `Err(iter_break(th, v))` stops the
/// iteration and makes `with_block` return `Ok(v)`.
pub fn with_block(th: &mut Thread, f: &mut dyn FnMut(&mut Thread, &[Value]) -> R, body: impl FnOnce(&mut Thread, Value) -> R) -> R {
    let mut fr: DynBlock = f;
    let slot = &mut fr as *mut DynBlock as u64;
    let p = native_proc(closure_proc_call, Value(slot | 1), -1, false);
    let g = root_scope();
    root(p);
    let r = body(th, p);
    drop(g);
    rproc(p).extra = Value::NIL;
    match r {
        Ok(v) => Ok(v),
        Err(e) => {
            if let Some(t) = pending_throw(th) {
                if t.kind == THROW_CATCH && t.tag == p {
                    let v = t.val;
                    th.head.pending = Value::NIL;
                    return Ok(v);
                }
            }
            Err(e)
        }
    }
}
/// Breaks out of the `with_block` whose closure is running with `v`.
pub fn iter_break(th: &mut Thread, v: Value) -> Exc {
    let tag = th.iter_stack.last().copied().unwrap_or(Value::NIL);
    th.head.pending = throw_new(THROW_CATCH, std::ptr::null_mut(), Value::NIL, tag, v);
    Exc
}
/// `recv.meth(*args) { |*x| f(x) }`.
pub fn iterate(th: &mut Thread, recv: Value, meth: Value, args: &[Value], f: &mut dyn FnMut(&mut Thread, &[Value]) -> R) -> R {
    with_block(th, f, |th, p| call_blk(th, recv, meth, args, p))
}
/// Packs block arguments the way Enumerable does (`|x|` sees one value).
pub fn pack_args(args: &[Value]) -> Value {
    match args.len() {
        0 => Value::NIL,
        1 => args[0],
        _ => ary_new(args.to_vec()),
    }
}
