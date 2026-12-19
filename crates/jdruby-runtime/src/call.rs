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
        // cpx: a leaf builtin's own trampoline (see `leaf_init`)
        MeKind::Builtin if builtin_fast_on() && m.ic[0] != 0 => unsafe { std::mem::transmute::<usize, JdFn>(m.ic[0] as usize) },
        MeKind::Builtin if builtin_fast_on() => builtin_fast_tramp,
        MeKind::Compiled => {
            // lazy code install (yj3): a promoted function's entries still
            // pointing at the interpreter trampoline get its code here, when
            // a call cache refills, instead of by a heap walk at install
            let h = CODE_HOOK.load(std::sync::atomic::Ordering::Relaxed);
            if h != 0 {
                let hook: fn(Value) -> usize = unsafe { std::mem::transmute(h) };
                let c = hook(me);
                if c != 0 {
                    m.func = unsafe { std::mem::transmute::<usize, JdFn>(c) };
                }
            }
            m.func
        }
        _ => m.func,
    }
}

static CODE_HOOK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Registers the interpreter's lazy-install hook: for a `Compiled` method
/// entry, the code to put into it now (0 = leave it).
pub fn set_code_hook(f: fn(Value) -> usize) {
    CODE_HOOK.store(f as usize, std::sync::atomic::Ordering::Relaxed);
}
unsafe extern "C" fn attr_reader_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    if argc == 0 && self_.is_heap() && (!ractor_seen() || current_ractor_id() == 1) {
        let m = rme(data);
        return ivar_get_cached(self_, m.extra, &mut m.ic);
    }
    builtin_tramp(th, self_, argc, argv, blk, data)
}
unsafe extern "C" fn attr_writer_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    if argc == 1 && self_.is_heap() && !hdr(self_).is_frozen() && kind_of_heap(self_) != Kind::Internal as u8 && (!ractor_seen() || current_ractor_id() == 1) {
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

/// cg28 `JDRUBY_BUILTIN_FAST=0`: call caches of builtins publish builtin_tramp (the
/// generic invoke path) instead of builtin_fast_tramp.
fn builtin_fast_on() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("JDRUBY_BUILTIN_FAST").as_deref() != Ok("0"))
}
/// Code pointer of a builtin method entry in a filled call cache (compiled code
/// calls it directly; the caller has checked the stack and cleared `th.kw`): the
/// common case (no keywords, no frame block involved, arity ok, no c_call trace)
/// pushes the builtin frame and calls the Rust function, without invoke's kind
/// dispatch, ruby2_keywords, stack and escape checks. Anything else: builtin_tramp.
pub unsafe extern "C" fn builtin_fast_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    let m = rme(data);
    if t.kw
        || m.kind != MeKind::Builtin
        || (m.arity != -1 && !arity_ok(m.arity, argc))
        || is_stack_proc(self_)
        || (is_stack_proc(blk) && !m.blk_ok)
        || !stack_ok(t)
        || trace_on(trace_ev::C_CALL | trace_ev::C_RETURN)
    {
        crate::cpx::bump(crate::cpx::C::builtin_fast_fallback);
        return builtin_tramp(th, self_, argc, argv, blk, data);
    }
    crate::cpx::bump(crate::cpx::C::builtin_fast);
    if crate::cpx::stats_on() {
        crate::cpx::bcall(data);
    }
    let args = if argc == 0 { &[][..] } else { std::slice::from_raw_parts(argv, argc) };
    let mut fr = Frame {
        prev: t.head.frame,
        self_,
        data,
        blk,
        env: Value::NIL,
        meta: std::ptr::null(),
        line: 0,
        flags: 0,
        specials: Value::NIL,
    };
    t.head.frame = &mut fr;
    let rfn = m.rfn.unwrap();
    let r = in_rust(t, |t| rfn(t, self_, args, blk));
    t.head.frame = fr.prev;
    unr(r)
}

// ---- leaf builtins (cpx, docs/adr/0008) -----------------------------------------
// ~15k of the ~41k builtin calls of a Rails request go to a handful of builtins
// that read their receiver and return (Module#===, is_a?, class, block_given?,
// String#to_s/empty?, Symbol#===, ...). Their call caches publish one of the
// trampolines below instead of builtin_fast_tramp: no builtin frame, no rooting
// switch, no stack / stack-proc checks: the Rust function is called directly.
// A builtin may be listed in `leaf_init` only if, for the arguments its trampoline
// lets through, it (1) never raises and never calls Ruby (a backtrace would lack
// its frame), (2) does not look at the frame chain, (3) ignores its block, and
// (4) allocates at most its result (rooting stays in compiled mode).
// `JDRUBY_LEAF=0` turns the registration off.
#[inline(always)]
fn leaf_ok(t: &Thread, argc: usize, n: usize) -> bool {
    !t.kw && argc == n && !trace_on(trace_ev::C_CALL | trace_ev::C_RETURN)
}
unsafe extern "C" fn leaf0_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    if !leaf_ok(t, argc, 0) {
        return builtin_fast_tramp(th, self_, argc, argv, blk, data);
    }
    crate::cpx::bump(crate::cpx::C::builtin_leaf);
    unr((rme(data).rfn.unwrap_unchecked())(t, self_, &[], Value::NIL))
}
unsafe extern "C" fn leaf1_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    if !leaf_ok(t, argc, 1) {
        return builtin_fast_tramp(th, self_, argc, argv, blk, data);
    }
    crate::cpx::bump(crate::cpx::C::builtin_leaf);
    unr((rme(data).rfn.unwrap_unchecked())(t, self_, std::slice::from_raw_parts(argv, 1), Value::NIL))
}
/// One argument that must be a class or module (is_a?, kind_of?, instance_of?
/// raise TypeError otherwise: that goes through the framed path).
unsafe extern "C" fn leaf1_mod_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    if !leaf_ok(t, argc, 1) || !is_class_or_module(*argv) {
        return builtin_fast_tramp(th, self_, argc, argv, blk, data);
    }
    crate::cpx::bump(crate::cpx::C::builtin_leaf);
    unr((rme(data).rfn.unwrap_unchecked())(t, self_, std::slice::from_raw_parts(argv, 1), Value::NIL))
}
/// Fixnum receiver and argument (Integer#=== with anything else may coerce).
unsafe extern "C" fn leaf1_fix_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    if !leaf_ok(t, argc, 1) || !self_.is_fixnum() || !(*argv).is_fixnum() {
        return builtin_fast_tramp(th, self_, argc, argv, blk, data);
    }
    crate::cpx::bump(crate::cpx::C::builtin_leaf);
    unr((rme(data).rfn.unwrap_unchecked())(t, self_, std::slice::from_raw_parts(argv, 1), Value::NIL))
}
/// cpx5: Hash#key?/fetch with an immediate key (Fixnum, static Symbol, nil,
/// true, false, Float): hashing and `key_eql` of such a key never call Ruby.
/// key? returns the answer; fetch only a hit (a miss raises or yields: framed path).
#[inline(always)]
fn leaf_hash_key_ok(t: &Thread, self_: Value, argc: usize, argv: *const Value) -> bool {
    leaf_ok(t, argc, 1) && is_hash(self_) && !unsafe { *argv }.is_heap()
}
unsafe extern "C" fn leaf_hash_key_p_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    if !leaf_hash_key_ok(t, self_, argc, argv) {
        return builtin_fast_tramp(th, self_, argc, argv, blk, data);
    }
    crate::cpx::bump(crate::cpx::C::builtin_leaf);
    match hash_get(t, self_, *argv) {
        Ok(v) => Value::from_bool(v.is_some()),
        Err(_) => Value::UNDEF,
    }
}
unsafe extern "C" fn leaf_hash_fetch_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    if leaf_hash_key_ok(t, self_, argc, argv) {
        if let Ok(Some(v)) = hash_get(t, self_, *argv) {
            crate::cpx::bump(crate::cpx::C::builtin_leaf);
            return v;
        }
    }
    builtin_fast_tramp(th, self_, argc, argv, blk, data)
}
/// Kernel#block_given?: without a builtin frame the caller's frame is the top one.
unsafe extern "C" fn leaf_block_given_tramp(th: *mut ThreadHead, self_: Value, argc: usize, argv: *const Value, blk: Value, data: Value) -> Value {
    let t = Thread::from_head(th);
    if !leaf_ok(t, argc, 0) {
        return builtin_fast_tramp(th, self_, argc, argv, blk, data);
    }
    crate::cpx::bump(crate::cpx::C::builtin_leaf);
    if frame_block(t.head.frame).truthy() { Value::TRUE } else { Value::FALSE }
}
/// Marks the leaf builtins (end of core boot: later definitions of the same
/// names, by Ruby code or extensions, are new method entries without the mark).
/// The trampoline lives in `RMe::ic[0]`, which only attribute entries use otherwise.
pub fn leaf_init() {
    if std::env::var("JDRUBY_LEAF").as_deref() == Ok("0") {
        return;
    }
    let c = &vm().c;
    let set = |cls: Value, name: &str, arity: i32, f: JdFn| {
        if !cls.is_heap() {
            return;
        }
        if let Some(&me) = cdata(cls).mtable.get(&intern(name).0) {
            let m = rme(me);
            if m.kind == MeKind::Builtin && m.arity == arity && m.rfn.is_some() {
                m.ic[0] = f as usize as u64;
            }
        }
    };
    set(c.module, "===", 1, leaf1_tramp);
    set(c.basic_object, "equal?", 1, leaf1_tramp);
    set(c.basic_object, "!", 0, leaf0_tramp);
    for n in ["class", "nil?", "frozen?"] {
        set(c.kernel, n, 0, leaf0_tramp);
    }
    for n in ["is_a?", "kind_of?", "instance_of?"] {
        set(c.kernel, n, 1, leaf1_mod_tramp);
    }
    set(c.kernel, "block_given?", 0, leaf_block_given_tramp);
    set(c.nil, "nil?", 0, leaf0_tramp);
    for n in ["to_s", "to_str", "empty?", "length", "size", "bytesize"] {
        set(c.string, n, 0, leaf0_tramp);
    }
    set(c.symbol, "===", 1, leaf1_tramp);
    set(c.symbol, "to_sym", 0, leaf0_tramp);
    set(c.integer, "===", 1, leaf1_fix_tramp);
    set(c.integer, "to_i", 0, leaf0_tramp);
    for cls in [c.array, c.hash] {
        for n in ["empty?", "length", "size"] {
            set(cls, n, 0, leaf0_tramp);
        }
    }
    if let Some(sc) = singleton_class_of(c.thread) {
        set(sc, "current", 0, leaf0_tramp);
    }
    // cpx5 (`JDRUBY_LEAF5=0`: not registered)
    if std::env::var("JDRUBY_LEAF5").as_deref() != Ok("0") {
        for n in ["key?", "has_key?", "include?", "member?"] {
            set(c.hash, n, 1, leaf_hash_key_p_tramp);
        }
        set(c.hash, "fetch", -1, leaf_hash_fetch_tramp);
        set(c.string, "freeze", 0, leaf0_tramp);
        // Array#first/last without an argument (leaf0_tramp checks argc == 0)
        for n in ["first", "last"] {
            set(c.array, n, -1, leaf0_tramp);
        }
    }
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

/// Recursive built-ins that descend without going through a Ruby send
/// need the same stack check as the normal call path.
#[inline]
pub fn check_native_stack(th: &mut Thread) -> R<()> {
    if stack_ok(th) { Ok(()) } else { Err(stack_overflow(th)) }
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
    if on { jdruby_gc::fl_set(v, FL_RUBY2_KW) } else { jdruby_gc::fl_clear(v, FL_RUBY2_KW) }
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
            MeKind::Compiled => m.meta(),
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

/// cpx `JDRUBY_CPX_STATS`: what `invoke` is asked to call.
#[cold]
#[inline(never)]
fn cpx_invoke_stats(m: &RMe, args: &[Value], kw: bool) {
    use crate::cpx::{bump, C};
    bump(match m.kind {
        MeKind::Compiled => C::invoke_compiled,
        MeKind::Builtin => C::invoke_builtin,
        MeKind::AttrReader | MeKind::AttrWriter => C::invoke_attr,
        _ => C::invoke_bmethod,
    });
    if !kw {
        return;
    }
    bump(C::invoke_kw);
    bump(match m.kind {
        MeKind::Compiled if !m.meta().is_null() => {
            let ps = unsafe { &(*m.meta()).params };
            if ps.kwrest_slot >= 0 {
                C::kw_callee_compiled_rest
            } else if ps.kw_count > 0 {
                C::kw_callee_compiled_named
            } else {
                C::kw_callee_compiled_nokw
            }
        }
        MeKind::Builtin => C::kw_callee_builtin,
        _ => C::kw_callee_other,
    });
    if let Some(&h) = args.last() {
        if is_hash(h) {
            bump(match hash_len(h) {
                0 | 1 => C::kw_hash_len_1,
                2 => C::kw_hash_len_2,
                3 => C::kw_hash_len_3,
                _ => C::kw_hash_len_more,
            });
        }
    }
}

fn invoke_install() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("JDRUBY_INVOKE_INSTALL").as_deref() != Ok("0"))
}

/// Calls method entry `me` on `recv`.
/// al1: may `me` receive flat keywords (args.rs kwflat_names)?
fn kwflat_callee(me: Value) -> bool {
    let m = rme(me);
    // al2: define_method bodies and Proc#call/()/yield/[]/=== run through
    // call_proc_full, which keeps or converts flat keywords per body
    match m.kind {
        MeKind::Bmethod => return is_proc(m.extra) && kwflat_proc_on(),
        MeKind::Builtin => {
            let Some(r) = m.rfn else { return false };
            return kwflat_proc_on() && KWFLAT_RFNS.iter().any(|f| f.load(std::sync::atomic::Ordering::Relaxed) == r as usize);
        }
        _ => {}
    }
    if !matches!(m.kind, MeKind::Compiled) || m.meta().is_null() {
        return false;
    }
    let ps = unsafe { &(*m.meta()).params };
    (ps.kw_count > 0 || ps.kwrest_slot >= 0) && ps.flags & PARAM_NO_KWARGS == 0
}
/// al2: builtins that pass their args and th.kw unchanged to call_proc_kw /
/// call_kw / call_public (Proc#call, Kernel#send, #__send__, #public_send),
/// registered by core with kwflat_builtin; 0 = free slot.
static KWFLAT_RFNS: [std::sync::atomic::AtomicUsize; 8] = [const { std::sync::atomic::AtomicUsize::new(0) }; 8];
pub fn kwflat_builtin(f: RFn) {
    use std::sync::atomic::Ordering::Relaxed;
    for s in &KWFLAT_RFNS {
        if s.load(Relaxed) == f as usize || s.compare_exchange(0, f as usize, Relaxed, Relaxed).is_ok() {
            return;
        }
    }
}
/// al2: JDRUBY_KWFLAT_PROC=0: define_method bodies / Proc#call get the Hash.
fn kwflat_proc_on() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("JDRUBY_KWFLAT_PROC").as_deref() != Ok("0"))
}
/// al2: may proc `pr` receive flat keywords (compiled body with keyword params)?
fn proc_kwflat_ok(pr: &RProc) -> bool {
    if pr.native.is_some() || pr.code.is_none() || pr.meta.is_null() {
        return false;
    }
    let ps = unsafe { &(*pr.meta).params };
    (ps.kw_count > 0 || ps.kwrest_slot >= 0) && ps.flags & PARAM_NO_KWARGS == 0
}
pub fn invoke(th: &mut Thread, recv: Value, me: Value, args: &[Value], blk: Value, kw: bool) -> R {
    // cg27: r2k_mark is a no-op without keywords; test kw here so the common
    // call does not pay the out-of-line call (1.1% of Rails CPU)
    if kw {
        // al1: flat keywords reach only a compiled callee with keyword
        // params (its prologue always runs bind_args); others get the Hash
        if crate::args::is_kwflat(args) && !kwflat_callee(me) {
            let _g = root_scope();
            let (v, k) = crate::args::kwflat_to_args(th, args)?;
            return invoke(th, recv, me, &v, blk, k);
        }
        if let Some(v) = r2k_mark(args, kw, me) {
            let _g = root_scope();
            root_all(&v);
            return invoke(th, recv, me, &v, blk, false);
        }
    }
    if !stack_ok(th) {
        return Err(stack_overflow(th));
    }
    let blk = if is_stack_proc(blk) && !blk_ok(me) {
        note_escape(me);
        block_escape(blk)
    } else {
        blk
    };
    let recv = recv_escape(recv, me);
    let m = rme(me);
    if crate::cpx::stats_on() {
        cpx_invoke_stats(m, args, kw);
    }
    match m.kind {
        MeKind::Compiled => {
            th.kw = kw;
            // cpx: entries only ever reached through invoke (super, Rust
            // callers, flagged sends) never refill a call cache, so they
            // stayed on the interpreter trampoline after their function was
            // promoted (tramp + enter: ~57 instructions per call): install
            // the promoted code here as direct_fn does (JDRUBY_INVOKE_INSTALL=0: off)
            let f = if invoke_install() { direct_fn(me) } else { m.func };
            invoke_compiled(th, recv, me, args, blk, f)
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
            ractor_ivar_check(th, recv, m.extra)?;
            let value = ivar_get_cached(recv, m.extra, &mut m.ic);
            if ractor_seen() && current_ractor_id() != 1 && is_class_or_module(recv) {
                ractor_iso_check(th, 3, recv, m.extra, value)?;
            }
            Ok(value)
        }
        MeKind::AttrWriter => {
            if args.len() != 1 {
                return Err(raise_argc(th, args.len(), 1, 1));
            }
            ractor_ivar_check(th, recv, m.extra)?;
            if !recv.is_heap() || is_frozen(recv) || kind_of_heap(recv) == Kind::Internal as u8 {
                ivar_set(th, recv, m.extra, args[0])?;
            } else {
                ivar_set_cached(recv, m.extra, args[0], &mut m.ic);
            }
            Ok(args[0])
        }
        MeKind::Bmethod => {
            if m.ic[0] != 0 && m.ic[0] != current_ractor_id() as u64 {
                return Err(th.runtime_error("defined with an un-shareable Proc in a different Ractor"));
            }
            // the body is a dedicated copy (define_method): give it the
            // method entry so explicit `super` inside it resolves
            let p = m.extra;
            // al2: flat keywords into a body without keyword params: the Hash
            if kw && is_proc(p) && crate::args::is_kwflat(args) && !proc_kwflat_ok(rproc(p)) {
                let _g = root_scope();
                let (v, k) = crate::args::kwflat_to_args(th, args)?;
                return invoke(th, recv, me, &v, blk, k);
            }
            // define_method bodies check arity like lambdas (the block code
            // itself is lenient); a keyword Hash counts as positional for a
            // body without keyword params (CRuby)
            if (!kw || !(is_proc(p) && proc_kwflat_ok(rproc(p)))) && m.arity >= 0 && args.len() != m.arity as usize && is_proc(p) && rproc(p).native.is_none() {
                return Err(builtin_arity_error(th, m.arity, args.len()));
            }
            if is_proc(p) && rproc(p).home_me != me {
                rproc(p).home_me = me;
                wb(p, me);
            }
            call_proc_full(th, p, recv, args, blk, kw, me)
        }
        MeKind::ZSuper => match method_body(class_of(recv), me) {
            Some(body) => invoke(th, recv, body, args, blk, kw),
            None if m.name != sym::METHOD_MISSING => method_missing(th, recv, m.name, args, blk, if kw { CALL_KWARGS } else { 0 }, None),
            None => Err(raise_no_method(th, recv, m.name, false, None)),
        },
        MeKind::Undef => Err(raise_no_method(th, recv, m.name, false, None)),
    }
}

/// Rust callers must restore rooting and normalise non-local breaks even
/// when calling a cached compiled entry.
#[inline(always)]
fn invoke_compiled(th: &mut Thread, recv: Value, me: Value, args: &[Value], blk: Value, f: JdFn) -> R {
    let r = in_compiled(th, |th| unsafe { f(th.head_ptr(), recv, args.len(), args.as_ptr(), blk, me) });
    if r.is_undef() {
        crate::exc::fix_dead_break(th);
    }
    chk(r)
}

/// Caller `self` for protected checks.
fn caller_self(th: &Thread) -> Value {
    let f = th.head.frame;
    if f.is_null() { vm().main_obj } else { unsafe { (*f).self_ } }
}

// public_send and Symbol#to_proc reject protected methods even when the
// caller is an instance of their owner. Protected sends never fill a cache.
const CALL_PUBLIC_ONLY: u64 = 1 << 16;

/// Full dispatch: lookup (with optional inline cache), visibility,
/// method_missing. `flags` are `CALL_*` (SPLAT/BLOCK_PASS already resolved).
const NTAB_N: usize = 2048;
struct NSlot {
    name: u64,
    flags: u64,
    gen: u64,
    cc: CallCache,
}
thread_local! {
    static NTAB: std::cell::UnsafeCell<[NSlot; NTAB_N]> =
        const { std::cell::UnsafeCell::new([const { NSlot { name: 0, flags: 0, gen: 0, cc: CallCache { words: [0; 4] } } }; NTAB_N]) };
}
/// `JDRUBY_NOCACHE_TAB=0`: dispatch without a site cache looks the method up every time (old).
#[inline]
fn ntab_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| !std::env::var("JDRUBY_NOCACHE_TAB").is_ok_and(|v| v == "0"))
}
/// The table's call cache for (cls, name, flags); reset when the slot held
/// another key or was filled before the last collection (class addresses
/// can be reused after a collection without a method-serial bump).
#[inline]
fn ntab_slot(cls: Value, name: Value, flags: u64) -> *mut CallCache {
    let fl = flags & (CALL_FCALL | CALL_ASSIGN);
    let gen = crate::class::gc_gen();
    // Only the upper bits select the slot. Mix in visibility there too so
    // send and public_send of the same name do not evict each other.
    let h = ((cls.0 >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ name.0.wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (fl << 53)) >> 53;
    NTAB.with(|t| {
        let s = unsafe { &mut (*t.get())[h as usize & (NTAB_N - 1)] };
        // dispatch checks the class and serial in cc on every probe.
        if s.name != name.0 || s.flags != fl || s.gen != gen {
            *s = NSlot { name: name.0, flags: fl, gen, cc: CallCache { words: [0; 4] } };
        }
        &mut s.cc as *mut CallCache
    })
}
/// cpx5 `JDRUBY_DISPATCH_DIRECT=0`: a cache hit in `dispatch` always goes through `invoke`.
fn dispatch_direct_on() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("JDRUBY_DISPATCH_DIRECT").as_deref() != Ok("0"))
}
/// The cache serial covers code promotion and tracing changes as well as
/// method redefinition. Builtin trampolines check arity, stack procs and
/// tracing themselves. Compiled methods can also use the cached pointer if
/// there are no keywords or stack procs for invoke to handle.
#[inline(always)]
fn hit_call(th: &mut Thread, recv: Value, w: [u64; 4], args: &[Value], blk: Value, kw: bool) -> R {
    let me = Value(w[2]);
    if !kw && w[3] != 0 && dispatch_direct_on() && stack_ok(th) {
        let f: JdFn = unsafe { std::mem::transmute::<usize, JdFn>(w[3] as usize) };
        match rme(me).kind {
            MeKind::Builtin => {
                th.kw = false;
                return chk(unsafe { f(th.head_ptr(), recv, args.len(), args.as_ptr(), blk, me) });
            }
            MeKind::Compiled if !is_stack_proc(blk) && !is_stack_proc(recv) => {
                th.kw = false;
                crate::cpx::bump(crate::cpx::C::invoke_compiled);
                return invoke_compiled(th, recv, me, args, blk, f);
            }
            _ => {}
        }
    }
    invoke(th, recv, me, args, blk, kw)
}
static WARN_UNUSED_BLOCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn enable_unused_block_warnings(enabled: bool) {
    // Inline caches for calls without a block can also fill the shared
    // dispatch table. Refresh both when the warning becomes enabled.
    if enabled && !WARN_UNUSED_BLOCK.swap(true, std::sync::atomic::Ordering::Relaxed) {
        vm().method_serial += 1;
    } else if !enabled {
        WARN_UNUSED_BLOCK.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
#[cold]
fn warn_unused_block(th: &mut Thread, me: Value) -> R<()> {
    let m = rme(me);
    if m.kind != MeKind::Compiled || m.warned_unused_block || m.name == sym::INITIALIZE {
        return Ok(());
    }
    let meta = m.meta();
    if meta.is_null() || unsafe { (*meta).flags } & FUNC_IGNORES_BLOCK == 0 {
        return Ok(());
    }
    m.warned_unused_block = true;
    let site = backtrace_site(th).map_or_else(String::new, |s| format!("{s}: "));
    let msg = format!("{site}warning: the block passed to '{}' defined at {}:{} may be ignored\n", crate::exc::me_label(me), meta_file(meta), unsafe { (*meta).line as i32 });
    call(th, vm().c.warning, intern("warn"), &[str_from(msg)])?;
    Ok(())
}
pub fn dispatch(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, flags: u64, cache: *mut CallCache) -> R {
    let cls = class_of(recv);
    let serial = vm().method_serial;
    let kw = flags & CALL_KWARGS != 0;
    // Only ordinary sends with a block. Implicit forwarding via super
    // and Class#new -> initialize should not produce a warning.
    let check_block = !blk.is_nil() && WARN_UNUSED_BLOCK.load(std::sync::atomic::Ordering::Relaxed);
    // lexical refinements of the calling scope: such sites never fill the cache, so
    // compiled direct calls and cached lookups only ever see unrefined results
    let refs = if refinements_on() { site_refs(th) } else { Value::NIL };
    // Keyword and splat sends reach this path even on a monomorphic hit.
    // Probe their site before touching the thread-local table.
    if !cache.is_null() && refs.is_nil() {
        let cc = unsafe { &*cache };
        if cc.words[0] == cls.0 && cc.words[1] == serial {
            crate::cpx::bump(crate::cpx::C::dispatch_hit);
            let words = cc.words;
            if check_block {
                warn_unused_block(th, Value(words[2]))?;
            }
            return hit_call(th, recv, words, args, blk, kw);
        }
    }
    // Calls without a site or missing their site can use the per-thread
    // table keyed by class, name and visibility-relevant flags.
    let tab = if refs.is_nil() && flags & CALL_ASSIGN == 0 && ntab_on() { ntab_slot(cls, name, flags) } else { std::ptr::null_mut() };
    if !tab.is_null() {
        let t = unsafe { &*tab };
        if t.words[0] == cls.0 && t.words[1] == serial {
            let words = t.words;
            if !cache.is_null() {
                unsafe { (*cache).words = words };
            }
            crate::cpx::bump(crate::cpx::C::dispatch_hit);
            if check_block {
                warn_unused_block(th, Value(words[2]))?;
            }
            return hit_call(th, recv, words, args, blk, kw);
        }
    }
    let cache = if cache.is_null() { tab } else { cache };
    if crate::cpx::stats_on() {
        use crate::cpx::{bump, C};
        bump(if !refs.is_nil() { C::dispatch_refined } else if cache.is_null() { C::dispatch_nocache } else { C::dispatch_miss });
    }
    if crate::class::dstats_on() {
        let fr = th.head.frame;
        crate::class::dstats_site_miss(cls, name, cache.is_null(), !cache.is_null() && unsafe { (*cache).words[0] } != 0, &|| {
            if fr.is_null() { "<none>".into() } else { crate::exc::frame_label(unsafe { &*fr }) }
        });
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
                if flags & CALL_PUBLIC_ONLY != 0 || !is_a(caller_self(th), owner) {
                    return method_missing(th, recv, name, args, blk, flags, Some(Visi::Protected));
                }
            }
        }
    }
    if check_block {
        warn_unused_block(th, me)?;
    }
    // yj6/cg27: compiled direct calls through a filled cache bypass invoke's
    // recv_escape; a Proc-class site caches only methods a frame block may
    // receive without escaping (recv_ok), the rest go through invoke always
    if !cache.is_null() && visi != Visi::Protected && (cls != vm().c.proc_ || recv_ok(me)) {
        let cc = unsafe { &mut *cache };
        cc.words = [cls.0, serial, me.0, direct_fn(me) as usize as u64];
        if !tab.is_null() && tab != cache {
            unsafe { (*tab).words = cc.words };
        }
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

/// (receiver bits, name bits, vcall) of the last miss handed to a user method_missing.
static mut MM_REASON: (u64, u64, bool) = (0, 0, false);
/// Was the last miss of `name` on `recv` that reached a user method_missing a vcall?
/// (consumed by BasicObject#method_missing)
pub fn mm_reason_vcall(recv: Value, name: Value) -> bool {
    unsafe {
        let r = MM_REASON;
        MM_REASON = (0, 0, false);
        r.0 == recv.0 && r.1 == name.0 && r.2
    }
}
pub fn method_missing(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, flags: u64, visi: Option<Visi>) -> R {
    let mm = find_method(class_of(recv), sym::METHOD_MISSING);
    match mm {
        Some(m) if rme(m).owner != vm().c.basic_object => {
            // CRuby ec->method_missing_reason: BasicObject#method_missing reached through
            // `super` from this user method_missing still knows the call was a vcall
            // (NameError "undefined local variable or method"; rspec-core ExampleGroup)
            unsafe { MM_REASON = (recv.0, name.0, flags & CALL_VCALL != 0) };
            let mut a = Vec::with_capacity(args.len() + 1);
            a.push(name);
            a.extend_from_slice(args);
            invoke(th, recv, m, &a, blk, flags & CALL_KWARGS != 0)
        }
        _ if flags & CALL_KWARGS != 0 && crate::args::is_kwflat(args) => {
            let _g = root_scope();
            let (v, _) = crate::args::kwflat_to_args(th, args)?;
            Err(raise_no_method_args(th, recv, name, flags & CALL_VCALL != 0, visi, &v))
        }
        _ => Err(raise_no_method_args(th, recv, name, flags & CALL_VCALL != 0, visi, args)),
    }
}

/// Expands `CALL_SPLAT` and `CALL_BLOCK_PASS`, then dispatches.
pub fn send_flags(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, flags: u64, cache: *mut CallCache) -> R {
    if flags & CALL_SPLAT_LEAD != 0 {
        return send_splat_lead(th, recv, name, args, blk, flags, cache);
    }
    if flags & CALL_BLOCK_PASS != 0 && crate::cpx::stats_on() {
        use crate::cpx::{bump, C};
        bump(if blk.is_nil() { C::bp_nil } else if is_proc(blk) { C::bp_proc } else if blk.is_static_sym() { C::bp_symbol } else { C::bp_other });
    }
    if flags & CALL_SPLAT != 0 && !args.is_empty() && !is_array(args[0]) {
        // al1: `f(*x)` passes x itself (lower.rs args): convert like Inst::Splat
        // (al3: also `f(*x, **h)`: [x, h, marker])
        let _g = root_scope();
        let a0 = root(crate::entry::splat(th, args[0])?);
        if args.len() == 1 {
            return send_flags(th, recv, name, &[a0], blk, flags, cache);
        }
        let mut v = args.to_vec();
        v[0] = a0;
        return send_flags(th, recv, name, &v, blk, flags, cache);
    }
    let blk = if flags & CALL_BLOCK_PASS != 0 { to_block(th, blk)? } else { blk };
    if flags & CALL_SPLAT != 0 && !args.is_empty() && is_array(args[0]) {
        let mut v: Vec<Value> = ary_ref(args[0]).clone();
        v.extend_from_slice(&args[1..]);
        // the elements live only in `v` if the callee mutates the array
        let _g = root_scope();
        root_all(&v);
        let f0 = flags;
        let flags = r2k_splat(&mut v, flags);
        if flags != f0 {
            root_all(&v);
        }
        let flags = fix_kw_flag(&v, flags);
        let (a, flags) = strip_empty_kw(&v, flags);
        // al1: v == args[0]'s elements unchanged: a rest param may share args[0]
        if args.len() == 1 && flags == f0 && crate::args::splat_rest_on() {
            crate::args::SPLAT_HINT.with(|c| c.set((a.as_ptr(), a.len(), args[0])));
            let r = dispatch(th, recv, name, a, blk, flags & !(CALL_SPLAT | CALL_BLOCK_PASS), cache);
            crate::args::SPLAT_HINT.with(|c| c.set((std::ptr::null(), 0, Value::NIL)));
            return r;
        }
        return dispatch(th, recv, name, a, blk, flags & !(CALL_SPLAT | CALL_BLOCK_PASS), cache);
    }
    let flags = fix_kw_flag(args, flags);
    let (a, flags) = strip_empty_kw(args, flags);
    dispatch(th, recv, name, a, blk, flags & !(CALL_SPLAT | CALL_BLOCK_PASS), cache)
}
/// al3: `f(a, b, *x)` / `f(a, ...)` lowered without the combined Array
/// (lower.rs args, CallFlags::lead): `args` = [lead.., splat operand, rest
/// (keywords)..], the lead count in the flags (CALL_SPLAT_LEAD). The operand
/// is converted like `Inst::Splat` (nothing was evaluated after it), then
/// the arguments go through the splat path as one Vec.
#[cold]
#[inline(never)]
fn send_splat_lead(th: &mut Thread, recv: Value, name: Value, args: &[Value], blk: Value, flags: u64, cache: *mut CallCache) -> R {
    let lead = ((flags >> CALL_LEAD_SHIFT) & 0xff) as usize;
    let flags = flags & !(CALL_SPLAT_LEAD | (0xff << CALL_LEAD_SHIFT));
    let _g = root_scope();
    let sp = args[lead];
    let sp = if is_array(sp) { sp } else { root(crate::entry::splat(th, sp)?) };
    let blk = if flags & CALL_BLOCK_PASS != 0 { to_block(th, blk)? } else { blk };
    let el = ary_ref(sp);
    let mut v: Vec<Value> = Vec::with_capacity(args.len() - 1 + el.len());
    v.extend_from_slice(&args[..lead]);
    v.extend_from_slice(el);
    v.extend_from_slice(&args[lead + 1..]);
    root_all(&v);
    let f0 = flags;
    let flags = r2k_splat(&mut v, flags);
    if flags != f0 {
        root_all(&v);
    }
    let flags = fix_kw_flag(&v, flags);
    let (a, flags) = strip_empty_kw(&v, flags);
    dispatch(th, recv, name, a, blk, flags & !(CALL_SPLAT | CALL_BLOCK_PASS), cache)
}
/// A `**h` that turned out empty passes no keywords at all.
fn fix_kw_flag(args: &[Value], flags: u64) -> u64 {
    if flags & CALL_KWARGS != 0 {
        match args.last() {
            Some(&h) if is_hash(h) || crate::args::is_kwflat(args) => flags,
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
            // al1: a borrowed empty/nil `**h` (args.rs is_kwflat) passes nothing
            if args.len() >= 2 && h.is_static_sym() && crate::args::kwflat_names(h).is_some_and(|n| n.is_empty()) {
                let b = args[args.len() - 2];
                if b.is_nil() || is_hash(b) && hash_len(b) == 0 {
                    return (&args[..args.len() - 2], flags & !CALL_KWARGS);
                }
            }
        }
    }
    (args, flags)
}

/// `&expr` → Proc (or nil).
pub fn to_block(th: &mut Thread, b: Value) -> R {
    if b.is_nil() {
        return Ok(b);
    }
    if is_proc(b) {
        rproc(b).forwarded = true;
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
        // CRuby 4 (rb_convert_type in vm_to_proc): conversion wording
        None => return Err(raise_conv(th, b, "Proc")),
    };
    if !is_proc(p) {
        let c = class_name(obj_class(b));
        return Err(th.type_error(format!("can't convert {} to Proc ({}#to_proc gives {})", c, c, class_name(obj_class(p)))));
    }
    rproc(p).forwarded = true;
    Ok(p)
}
fn sym_proc_call(th: &mut Thread, p: Value, args: &[Value], blk: Value) -> R {
    if args.is_empty() {
        return Err(th.arg_error("no receiver given"));
    }
    let name = rproc(p).extra;
    let kw = th.take_kw();
    call_public(th, args[0], name, &args[1..], blk, kw)
}
/// `&:sym` at a call site with active refinements: extra = [sym, refs].
fn sym_proc_call_refined(th: &mut Thread, p: Value, args: &[Value], blk: Value) -> R {
    if args.is_empty() {
        return Err(th.arg_error("no receiver given"));
    }
    let x = ary_ref(rproc(p).extra);
    let (name, refs) = (x[0], x[1]);
    let kw = th.take_kw();
    let me = match find_method_refined(class_of(args[0]), name, refs) {
        Some(m) if rme(m).visi == Visi::Public => m,
        Some(m) => return method_missing(th, args[0], name, &args[1..], blk, if kw { CALL_KWARGS } else { 0 }, Some(rme(m).visi)),
        None => return call_public(th, args[0], name, &args[1..], blk, kw),
    };
    invoke(th, args[0], me, &args[1..], blk, kw)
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
    let f = CALL_PUBLIC_ONLY | if kw { CALL_KWARGS } else { 0 };
    let (args, f) = strip_empty_kw(args, f);
    dispatch(th, recv, name, args, blk, f, std::ptr::null_mut())
}
pub fn call_str(th: &mut Thread, recv: Value, name: &str, args: &[Value]) -> R {
    call(th, recv, intern(name), args)
}
pub fn me_arity(me: Value) -> i32 {
    let m = rme(me);
    match m.kind {
        MeKind::Builtin if !method_implemented(me) => 0,
        MeKind::AttrReader => 0,
        MeKind::AttrWriter => 1,
        MeKind::Bmethod => proc_arity(m.extra),
        _ if !m.meta().is_null() => {
            // CRuby rb_method_entry_arity (iseq min/max): optional keywords make it -(req+1)
            let ps = unsafe { &(*m.meta()).params };
            let min = (ps.req + ps.post) as i32 + if ps.kw_required > 0 { 1 } else { 0 };
            let max = (ps.req + ps.opt + ps.post) as i32 + if ps.kw_count > 0 || ps.kwrest_slot >= 0 { 1 } else { 0 };
            if ps.rest_slot < 0 && min == max { min } else { -(min + 1) }
        }
        _ => m.arity,
    }
}

/// Like rb_check_funcall, ask a user-defined respond_to? before invoking
/// a conversion and allow method_missing to provide a dynamic conversion.
pub fn check_funcall(th: &mut Thread, recv: Value, name: Value, args: &[Value]) -> R<Option<Value>> {
    // MovedObject's missing method raises on explicit sends, but an
    // implicit conversion must report that no conversion exists.
    if is_moved(recv) {
        return Ok(None);
    }
    let k = class_of(recv);
    let custom = |id| find_method(k, id).filter(|&me| rme(me).kind != MeKind::Builtin);
    let rt = custom(sym::RESPOND_TO);
    if let Some(me) = rt {
        let answer = if me_arity(me) == 1 {
            warn_respond_to_arity(th, me, name)?;
            call(th, recv, sym::RESPOND_TO, &[name])?
        } else {
            call(th, recv, sym::RESPOND_TO, &[name, Value::TRUE])?
        };
        if !answer.truthy() {
            return Ok(None);
        }
    }
    if find_method(k, name).is_some() {
        return call(th, recv, name, args).map(Some);
    }
    if custom(sym::RESPOND_TO_MISSING).is_some() {
        if !call(th, recv, sym::RESPOND_TO_MISSING, &[name, Value::TRUE])?.truthy() {
            return Ok(None);
        }
        return call(th, recv, name, args).map(Some);
    }
    if custom(sym::METHOD_MISSING).is_none() {
        return Ok(None);
    }
    match call(th, recv, name, args) {
        Ok(v) => Ok(Some(v)),
        Err(_) if rt.is_none() && is_exception(th.head.pending) && is_a(th.head.pending, vm().c.no_method_error) => {
            th.clear_pending();
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

#[cold]
fn warn_respond_to_arity(th: &mut Thread, me: Value, name: Value) -> R<()> {
    let w = vm().c.warning;
    if gvar_raw("$VERBOSE").is_nil() || !call(th, w, sym::AREF, &[intern("deprecated")])?.truthy() {
        return Ok(());
    }
    let site = backtrace_site(th).map_or_else(String::new, |s| format!("{s}: "));
    let meta = rme(me).meta();
    let loc = if meta.is_null() { String::new() } else { format!("{}:{}: ", meta_file(meta), unsafe { (*meta).line }) };
    let msg = format!("{site}warning: {}#respond_to?(:{}) uses the deprecated method signature, which takes one parameter\n{loc}warning: respond_to? is defined here\n", class_name(rme(me).owner), sym_str(name));
    call(th, w, intern("warn"), &[str_from(msg)])?;
    Ok(())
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
    // identity `==` (nil, Class, plain objects) and a != b here: false
    if crate::entry::ident_op(a, sym::EQ) {
        return Ok(false);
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
        // compat9: the exact C long range (CRuby rb_num2long: -2**63 <= f < 2**63)
        if (-9223372036854775808.0..9223372036854775808.0).contains(&f) {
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
    if v == Value::TRUE || v == Value::FALSE {
        return Err(th.type_error(format!("no implicit conversion to float from {}", v.truthy())));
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
        return Ok(intern_bytes_enc(&rstr(v).s, str_enc(v)));
    }
    match call_opt(th, v, sym::TO_STR, &[])? {
        Some(s) if is_string(s) => Ok(intern_bytes_enc(&rstr(s).s, str_enc(s))),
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
    match check_funcall(th, v, sym::TO_ARY, &[])? {
        Some(a) if is_array(a) => Ok(Some(a)),
        Some(a) if a.is_nil() => Ok(None),
        Some(a) => {
            let c = class_name(obj_class(v));
            Err(th.type_error(format!("can't convert {} to Array ({}#to_ary gives {})", c, c, class_name(obj_class(a)))))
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
pub fn is_block_frame(fr: &Frame) -> bool {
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
    if is_block_frame(f) || (!f.meta.is_null() && unsafe { (*f.meta).kind } == FuncKind::Eval && is_proc(f.data)) {
        rproc(f.data).home_me
    } else if is_internal(f.data, INT_ME) {
        f.data
    } else {
        Value::NIL
    }
}

pub fn make_proc(fr: *mut Frame, code: JdFn, meta: *const FuncMeta, env: Value, lambda: bool) -> Value {
    // yj7: a heap proc never points at a frame Env (its creator's too)
    let env = env_escape(env);
    if !fr.is_null() {
        env_escape(unsafe { (*fr).env });
    }
    let v = proc_alloc();
    fill_proc(v, fr, code, meta, env, lambda);
    crate::cpx::bump(crate::cpx::C::heap_proc_made);
    if stack_proc_state() == 2 {
        if STACK_STATS.load(std::sync::atomic::Ordering::Relaxed) {
            HEAP_MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        // a heap proc must never point at a frame-allocated one
        // (cleared first: no heap -> stack pointer while escaping allocates)
        let (ob, cd) = (rproc(v).outer_blk, rproc(v).creator_data);
        if is_stack_proc(ob) {
            rproc(v).outer_blk = Value::NIL;
        }
        if is_stack_proc(cd) {
            rproc(v).creator_data = Value::NIL;
        }
        if is_stack_proc(ob) {
            let o = block_escape(ob);
            rproc(v).outer_blk = o;
            wb(v, o);
        }
        if is_stack_proc(cd) {
            let o = block_escape(cd);
            rproc(v).creator_data = o;
            wb(v, o);
        }
    }
    blk_env_fill(fr);
    v
}
fn fill_proc(v: Value, fr: *mut Frame, code: JdFn, meta: *const FuncMeta, env: Value, lambda: bool) {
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
        return;
    }
    let f = unsafe { &*fr };
    p.self_ = f.self_;
    p.creator_data = f.data;
    // a heap proc: the creator's Env was escaped by the caller (env_live = heap)
    p.creator_env = if is_stack_proc(v) { f.env } else { env_live(f.env) };
    if is_block_frame(f) {
        let parent = rproc(f.data);
        p.outer_blk = parent.outer_blk;
        p.isolated_yield = parent.isolated_yield;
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
        // yj8: a proc made by code evaluated on a binding: $~ (and return)
        // go to the binding's home frame (binding.rs binding_svar_home)
        p.home = crate::binding::svar_home_of(fr);
        p.home_me = frame_me(fr);
        if is_proc(f.data) {
            p.home_lambda = rproc(f.data).home_lambda;
            p.isolated_yield = rproc(f.data).isolated_yield;
        }
        p.home_meta = f.meta;
        p.depth = 1;
    }
}

// ---- yj4: frame-allocated block handlers (stack procs) -----------------------------------
// A block literal passed to a call may be built in the caller's native frame
// (an RProc with FL_STACK, see interp send()). It may only reach callees that
// cannot keep it: Ruby methods without a block parameter, `...` or
// binding/eval (FUNC_FULL_ENV), and builtins flagged `blk_ok` (yield-only).
// Every other boundary (`invoke`) calls `block_escape` first: a heap copy,
// idempotent (the stack proc's `extra` forwards to it). Heap objects never
// point at a stack proc: make_proc, eval_data, binding_of_frame and
// jd_rt_block_proc escape. Default on (yj6); JDRUBY_STACK_PROC=0 disables it;
// JDRUBY_STACK_PROC_CHECK=1 verifies every use against a live set with a
// generation stamp and aborts on use after the frame returned.
static STACK_PROC: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static STACK_STATS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STACK_WHY: std::sync::Mutex<Option<std::collections::HashMap<String, u64>>> = std::sync::Mutex::new(None);
#[cold]
fn stack_note(me: Value) {
    let m = rme(me);
    let k = format!("{:?} {}#{}", m.kind, class_name(m.owner), sym_str(m.name));
    *STACK_WHY.lock().unwrap().get_or_insert_with(Default::default).entry(k).or_insert(0) += 1;
}
/// Stats: a stack proc escapes at the boundary of method entry `me`.
#[inline]
pub fn note_escape(me: Value) {
    if STACK_STATS.load(std::sync::atomic::Ordering::Relaxed) {
        stack_note(me);
    }
}
#[cold]
fn stack_report() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut v: Vec<(String, u64)> = STACK_WHY.lock().unwrap().as_ref().map_or(vec![], |h| h.iter().map(|(a, b)| (a.clone(), *b)).collect());
    v.sort_by(|a, b| b.1.cmp(&a.1));
    eprintln!("[stack_proc] heap-made {} stack-made {} escaped {} top escapes: {:?}", HEAP_MADE.load(Relaxed), STACK_MADE.load(Relaxed), STACK_ESCAPED.load(Relaxed), &v[..v.len().min(25)]);
    let hw: Vec<u64> = STACK_ENV_HEAP.iter().map(|a| a.load(Relaxed)).collect();
    eprintln!("[stack_env] stack-made {} escaped {} interp heap (off/full_env/large/deopt/kind) {:?}", STACK_ENV_MADE.load(Relaxed), STACK_ENV_ESCAPED.load(Relaxed), hw);
}
static STACK_CHECK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Stack procs made / escaped (JDRUBY_STACK_PROC_STATS=1 prints them at exit).
pub static STACK_MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static HEAP_MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static STACK_ESCAPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
thread_local! {
    static STACK_LIVE: std::cell::RefCell<Vec<(usize, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
    static STACK_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}
#[inline(always)]
fn stack_proc_state() -> u8 {
    STACK_PROC.load(std::sync::atomic::Ordering::Relaxed)
}
/// Whether block literals may be frame-allocated (JDRUBY_STACK_PROC=1).
#[inline]
pub fn stack_proc_on() -> bool {
    match stack_proc_state() {
        2 => true,
        1 => false,
        _ => stack_proc_init(),
    }
}
/// Yield-only builtins (each one read: never stores its block, passes it
/// on only through calls, which re-check at `invoke`).
/// yj5 widened it (each implementation read in jdruby-core array.rs, hash.rs,
/// enumerable.rs, string.rs, kernel.rs, conc.rs): Enumerable methods reach
/// the block only from inside the `with_block` native closure, which is
/// disabled when the call returns. Only entries whose owner is exactly the
/// named class/module are flagged (a redefinition loses the flag).
const STACK_OK_BUILTINS: [(&str, &[&str]); 12] = [
    (
        "Array",
        &[
            "each", "each_index", "each_with_index", "reverse_each", "map", "collect", "map!", "collect!", "select", "filter", "reject",
            "any?", "all?", "none?", "find", "detect", "find_index", "index", "count", "sum", "inject", "reduce", "each_with_object",
            "flat_map", "sort_by", "min_by", "max_by", "group_by", "partition", "uniq", "delete_if", "keep_if", "reject!", "select!",
            "filter!", "sort", "sort!", "sort_by!", "filter_map", "each_slice", "each_cons", "initialize",
            // yj6 (array.rs a_delete: yield1 only)
            "delete",
        ],
    ),
    // forwards the block to `initialize` through invoke (call.rs new_instance)
    ("Class", &["new"]),
    (
        "Hash",
        &[
            "each", "each_pair", "each_key", "each_value", "fetch", "any?", "count", "select", "filter", "reject", "select!", "filter!",
            "reject!", "keep_if", "delete_if", "map", "filter_map", "transform_values", "transform_keys", "sum",
            // yj6 (hash.rs h_delete, h_transform_keys_bang, transform_values!: yield1 only)
            "delete", "transform_keys!", "transform_values!",
        ],
    ),
    ("Integer", &["times", "upto"]),
    ("Range", &["each"]),
    // yj6: send/public_send/__send__ (kernel.rs k_send, k_public_send): the
    // block goes on only through call_kw/call_public -> dispatch -> invoke
    ("Kernel", &["tap", "then", "catch", "loop", "send", "public_send"]),
    ("BasicObject", &["__send__"]),
    (
        "Enumerable",
        &[
            "map", "flat_map", "select", "filter", "reject", "filter_map", "find", "detect", "find_index", "each_with_index",
            "each_with_object", "inject", "reduce", "sum", "count", "min_by", "max_by", "sort_by", "group_by", "partition", "any?",
            "all?", "none?", "each_slice", "each_cons",
            // yj6 (enumerable.rs e_take_while/e_drop_while: yv inside each_val)
            "take_while", "drop_while",
        ],
    ),
    // yj6: sub!/gsub! share sub_impl with sub/gsub
    ("String", &["gsub", "sub", "scan", "each_line", "each_char", "each_byte", "sub!", "gsub!"]),
    ("Thread::Mutex", &["synchronize"]),
    ("Monitor", &["synchronize", "mon_synchronize"]),
    // yj7: proc_.rs p_call -> call_proc_full, which re-checks the block
    // against the called proc (proc_blk_ok) and escapes it otherwise
    ("Proc", &["call", "()", "yield", "[]", "==="]),
];
#[cold]
fn stack_proc_init() -> bool {
    // yj6: default ON; JDRUBY_STACK_PROC=0 kills
    let on = std::env::var("JDRUBY_STACK_PROC").map_or(true, |v| v != "0");
    STACK_CHECK.store(std::env::var("JDRUBY_STACK_PROC_CHECK").map_or(false, |v| v == "1"), std::sync::atomic::Ordering::Relaxed);
    if on {
        let c = &vm().c;
        // yj7: JDRUBY_STACK_PROC_PCALL=0: Proc#call gets the heap copy (yj6 rule)
        let pcall = std::env::var("JDRUBY_STACK_PROC_PCALL").map_or(true, |v| v != "0");
        for (cn, names) in STACK_OK_BUILTINS {
            if cn == "Proc" && !pcall {
                continue;
            }
            let cls = match cn {
                "Array" => c.array,
                "Hash" => c.hash,
                "Integer" => c.integer,
                "Range" => c.range,
                "Kernel" => c.kernel,
                "Enumerable" => c.enumerable,
                "String" => c.string,
                path => path.split("::").try_fold(c.object, |k, n| if k.is_heap() { const_get_own(k, intern(n)) } else { None }).unwrap_or(Value::NIL),
            };
            if !cls.is_heap() {
                continue;
            }
            for n in names {
                if let Some(me) = find_method(cls, intern(n)) {
                    let m = rme(me);
                    if m.kind == MeKind::Builtin && m.owner == cls {
                        m.blk_ok = true;
                    }
                }
            }
        }
        if std::env::var("JDRUBY_STACK_PROC_STATS").map_or(false, |v| v == "1") {
            STACK_STATS.store(true, std::sync::atomic::Ordering::Relaxed);
            extern "C" fn report() {
                stack_report();
            }
            extern "C" {
                fn atexit(f: extern "C" fn()) -> i32;
            }
            unsafe { atexit(report) };
        }
    }
    STACK_PROC.store(if on { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
    on
}
#[inline(always)]
pub fn is_stack_proc(v: Value) -> bool {
    v.is_heap() && hdr(v).flags & FL_STACK != 0
}
/// May a frame-allocated block be passed to method entry `me`?
pub fn blk_ok(me: Value) -> bool {
    if !is_internal(me, INT_ME) {
        return false;
    }
    let m = rme(me);
    match m.kind {
        MeKind::Builtin => m.blk_ok,
        // yj7: define_method bodies run through call_proc_full (proc_blk_ok)
        MeKind::Bmethod => is_proc(m.extra) && rproc(m.extra).native.is_none() && pcall_ok(),
        MeKind::Compiled => {
            let mp = m.meta();
            if mp.is_null() {
                return false;
            }
            let mt = unsafe { &*mp };
            // yj6: FUNC_FULL_ENV (binding/eval/zsuper in a block) alone is
            // harmless without a block parameter: the block is not in the
            // Env, and binding_of_frame / eval_data / make_proc escape it
            matches!(mt.kind, FuncKind::Method)
                && (mt.params.flags & PARAM_FORWARD_ALL == 0 || fwd_all_ok())
                && if mt.params.block_slot < 0 {
                    full_env_ok() || mt.flags & FUNC_FULL_ENV == 0
                } else {
                    mt.flags & FUNC_FULL_ENV == 0 && mt.flags & jdruby_abi::FUNC_BLK_NOESCAPE != 0 && proc_call_builtin()
                }
        }
        _ => false,
    }
}
/// yj7: JDRUBY_STACK_PROC_PCALL=0: Proc#call / define_method bodies get heap blocks.
fn pcall_ok() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static V: AtomicU8 = AtomicU8::new(0);
    match V.load(Relaxed) {
        0 => {
            let on = std::env::var("JDRUBY_STACK_PROC_PCALL").map_or(true, |v| v != "0");
            V.store(1 + on as u8, Relaxed);
            on
        }
        v => v == 2,
    }
}
/// yj7: frame blocks escaped because the called proc could keep them.
pub static STACK_PROC_CALL_ESC: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// yj7: may proc `p` receive a frame block as its block? Only a compiled
/// block/lambda body without a block parameter (yield inside it targets the
/// home method's block; binding/Proc.new/eval escape the frame block).
#[inline]
pub fn proc_blk_ok(p: &RProc) -> bool {
    if p.native.is_some() || p.meta.is_null() {
        return false;
    }
    let mt = unsafe { &*p.meta };
    matches!(mt.kind, FuncKind::Block | FuncKind::Lambda) && mt.params.block_slot < 0 && mt.params.flags & PARAM_FORWARD_ALL == 0
}
/// yj7: `(...)` methods receive a frame block when their hidden "&" does
/// not escape (FUNC_BLK_NOESCAPE); JDRUBY_STACK_PROC_FWDALL=0: never.
fn fwd_all_ok() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static V: AtomicU8 = AtomicU8::new(0);
    match V.load(Relaxed) {
        0 => {
            let on = std::env::var("JDRUBY_STACK_PROC_FWDALL").map_or(true, |v| v != "0");
            V.store(1 + on as u8, Relaxed);
            on
        }
        v => v == 2,
    }
}
/// JDRUBY_STACK_PROC_FULLENV=0 restores yj5's rule (full_env methods never
/// receive a frame block).
fn full_env_ok() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static V: AtomicU8 = AtomicU8::new(0);
    match V.load(Relaxed) {
        0 => {
            let on = std::env::var("JDRUBY_STACK_PROC_FULLENV").map_or(true, |v| v != "0");
            V.store(1 + on as u8, Relaxed);
            on
        }
        v => v == 2,
    }
}
/// `blk.call` in a FUNC_BLK_NOESCAPE method runs the builtin Proc#call
/// (a Ruby redefinition would receive the frame block as `self`). Cached
/// per method serial.
fn proc_call_builtin() -> bool {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static C: AtomicU64 = AtomicU64::new(u64::MAX);
    let ser = vm().method_serial;
    let c = C.load(Relaxed);
    if c >> 1 == ser & (u64::MAX >> 1) {
        return c & 1 != 0;
    }
    let pc = vm().c.proc_;
    let ok = find_method(pc, intern("call")).is_some_and(|me| {
        let m = rme(me);
        m.kind == MeKind::Builtin && m.owner == pc
    });
    C.store((ser << 1) | ok as u64, Relaxed);
    ok
}
/// A frame block as the receiver of `me`: only builtin Proc methods that
/// cannot keep `self` see the frame block; anything else (a Ruby
/// redefinition of Proc#call, Kernel methods, to_proc returning self)
/// receives the heap copy (yj6: closes the "Proc#call redefined while a
/// frame block is bound" gap for every dispatch through `invoke`).
#[inline]
pub fn recv_escape(recv: Value, me: Value) -> Value {
    if !is_stack_proc(recv) || recv_ok(me) {
        return recv;
    }
    note_escape(me);
    block_escape(recv)
}
fn recv_ok(me: Value) -> bool {
    if !is_internal(me, INT_ME) {
        return false;
    }
    let m = rme(me);
    m.kind == MeKind::Builtin
        && m.owner == vm().c.proc_
        && matches!(sym_str(m.name), "call" | "()" | "yield" | "===" | "[]" | "arity" | "lambda?" | "parameters" | "source_location")
}
/// Builds a stack proc in `slot` (a local of the caller) for a block literal.
/// # Safety
/// `slot` must stay valid and unmoved until `stack_proc_exit(v)`.
#[inline]
pub unsafe fn stack_proc_make(slot: *mut RProc, fr: *mut Frame, code: JdFn, meta: *const FuncMeta, env: Value) -> Value {
    // cpx2: a frame block handler written field by field (every RProc field
    // is stored once: no memset, no generic fill_proc, no cref walk when the
    // creator's method entry / parent block carries the cref). ~6.7k per
    // Rails request, was ~230 instructions each (docs/adr/0008).
    // JDRUBY_STACK_PROC_LEAN=0, CHECK and STATS modes take the old path.
    if fr.is_null() || !stack_proc_lean() || STACK_CHECK.load(std::sync::atomic::Ordering::Relaxed) || STACK_STATS.load(std::sync::atomic::Ordering::Relaxed) {
        return stack_proc_make_slow(slot, fr, code, meta, env);
    }
    let f = &*fr;
    let d = f.data;
    let p = &mut *slot;
    p.b.h.flags = Kind::Proc as u64 | FL_STACK;
    p.b.h.class = vm().c.proc_;
    p.env = env;
    p.self_ = f.self_;
    p.code = Some(code);
    p.meta = meta;
    p.creator = fr;
    p.lambda = false;
    p.from_method = false;
    p.forwarded = false;
    p.isolated_yield = false;
    p.native = None;
    p.extra = Value::NIL;
    p.arity = -1;
    p.creator_data = d;
    p.creator_env = f.env;
    if is_block_frame(f) {
        let parent = rproc(d);
        p.cref = if parent.cref.truthy() { parent.cref } else { cref_of(fr) };
        p.outer_blk = parent.outer_blk;
        p.isolated_yield = parent.isolated_yield;
        p.home_me = parent.home_me;
        p.home_meta = parent.home_meta;
        p.depth = parent.depth + 1;
        if parent.lambda {
            p.home = fr;
            p.home_lambda = d;
        } else {
            p.home = parent.home;
            p.home_lambda = parent.home_lambda;
        }
    } else {
        let is_me = is_internal(d, INT_ME);
        p.cref = if is_me && rme(d).cref.truthy() { rme(d).cref } else { cref_of(fr) };
        p.outer_blk = f.blk;
        p.home = if is_me { fr } else { crate::binding::svar_home_of(fr) };
        p.home_me = if is_me { d } else { frame_me(fr) };
        p.home_lambda = if is_proc(d) { rproc(d).home_lambda } else { Value::NIL };
        if is_proc(d) {
            p.isolated_yield = rproc(d).isolated_yield;
        }
        p.home_meta = f.meta;
        p.depth = 1;
    }
    // (blocks are made on the one running VM thread: a plain add, no lock prefix)
    STACK_MADE.store(STACK_MADE.load(std::sync::atomic::Ordering::Relaxed).wrapping_add(1), std::sync::atomic::Ordering::Relaxed);
    Value::from_ptr(slot as *mut Header)
}
/// cpx2 `JDRUBY_STACK_PROC_LEAN=0`: the old generic fill (memset + fill_proc).
fn stack_proc_lean() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static V: AtomicU8 = AtomicU8::new(0);
    match V.load(Relaxed) {
        0 => {
            let on = std::env::var("JDRUBY_STACK_PROC_LEAN").map_or(true, |v| v != "0");
            V.store(1 + on as u8, Relaxed);
            on
        }
        v => v == 2,
    }
}
#[cold]
unsafe fn stack_proc_make_slow(slot: *mut RProc, fr: *mut Frame, code: JdFn, meta: *const FuncMeta, env: Value) -> Value {
    std::ptr::write_bytes(slot as *mut u8, 0, std::mem::size_of::<RProc>());
    let h = slot as *mut Header;
    (*h).flags = Kind::Proc as u64 | FL_STACK;
    (*h).class = vm().c.proc_;
    let v = Value::from_ptr(h);
    let p = rproc(v);
    p.env = Value::NIL;
    p.self_ = Value::NIL;
    p.cref = Value::NIL;
    p.outer_blk = Value::NIL;
    p.home_me = Value::NIL;
    p.home_lambda = Value::NIL;
    p.extra = Value::NIL;
    p.creator_data = Value::NIL;
    p.creator_env = Value::NIL;
    p.arity = -1;
    fill_proc(v, fr, code, meta, env, false);
    let n = STACK_MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if n & 0xfffff == 0xfffff && STACK_STATS.load(std::sync::atomic::Ordering::Relaxed) {
        stack_report();
    }
    if STACK_CHECK.load(std::sync::atomic::Ordering::Relaxed) {
        let g = STACK_GEN.with(|g| {
            let x = g.get();
            g.set((x as u32).wrapping_add(1).max(1) as u64);
            x
        });
        STACK_LIVE.with(|l| l.borrow_mut().push((v.0 as usize, g)));
        stack_stamp_set(v, g);
    }
    v
}
// generation stamp: kept in `arity`, which is only read for procs without
// meta (native procs); a stack proc always has meta
fn stack_stamp_set(v: Value, g: u64) {
    rproc(v).arity = g as u32 as i32;
}
fn stack_stamp(v: Value) -> u64 {
    rproc(v).arity as u32 as u64
}
/// End of the call the stack proc `v` was made for (CHECK: unregister + poison).
#[inline]
pub fn stack_proc_exit(v: Value) {
    if STACK_CHECK.load(std::sync::atomic::Ordering::Relaxed) {
        let g = stack_stamp(v);
        let found = STACK_LIVE.with(|l| {
            let mut l = l.borrow_mut();
            match l.iter().rposition(|e| *e == (v.0 as usize, g)) {
                Some(i) => {
                    l.remove(i);
                    true
                }
                None => false,
            }
        });
        if !found {
            stack_check_fail(v, "exit of a stack proc that is not live");
        }
        stack_stamp_set(v, 0);
        rproc(v).code = None;
    }
}
#[cold]
#[inline(never)]
fn stack_check_fail(v: Value, what: &str) -> ! {
    eprintln!("JDRUBY_STACK_PROC_CHECK: {} ({:#x}, stamp {})", what, v.0, stack_stamp(v));
    eprintln!("{}", std::backtrace::Backtrace::force_capture());
    std::process::abort();
}
/// CHECK mode: `v`, if a stack proc, is still live.
#[inline]
pub fn stack_proc_verify(v: Value) {
    if STACK_CHECK.load(std::sync::atomic::Ordering::Relaxed) && is_stack_proc(v) {
        let g = stack_stamp(v);
        let ok = g != 0 && STACK_LIVE.with(|l| l.borrow().iter().any(|e| *e == (v.0 as usize, g)));
        if !ok {
            stack_check_fail(v, "use of a stack proc after its frame returned");
        }
    }
}
/// THE materialisation function: the heap Proc for block `v` (identity for
/// anything that is not a stack proc; the same heap Proc on every call).
pub fn block_escape(v: Value) -> Value {
    if !is_stack_proc(v) {
        return v;
    }
    stack_proc_verify(v);
    if rproc(v).extra.is_heap() {
        return rproc(v).extra;
    }
    // yj7: the Envs first (allocates); the stack proc then points at the
    // heap copies too (later calls through it skip the forward)
    let env = env_escape(rproc(v).env);
    rproc(v).env = env;
    let cenv = env_escape(rproc(v).creator_env);
    rproc(v).creator_env = cenv;
    let h = proc_alloc();
    unsafe {
        let off = std::mem::size_of::<RBasic>();
        std::ptr::copy_nonoverlapping((v.as_ptr() as *const u8).add(off), (h.as_ptr() as *mut u8).add(off), std::mem::size_of::<RProc>() - off);
    }
    rproc(h).extra = Value::NIL;
    rproc(v).extra = h;
    STACK_ESCAPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // no heap -> stack pointer while the next allocation may collect
    let (ob, cd) = (rproc(h).outer_blk, rproc(h).creator_data);
    if is_stack_proc(ob) {
        rproc(h).outer_blk = Value::NIL;
    }
    if is_stack_proc(cd) {
        rproc(h).creator_data = Value::NIL;
    }
    if is_stack_proc(ob) {
        let o = block_escape(ob);
        rproc(h).outer_blk = o;
        wb(h, o);
    }
    if is_stack_proc(cd) {
        let o = block_escape(cd);
        rproc(h).creator_data = o;
        wb(h, o);
    }
    // the creator of a stack proc is live
    blk_env_fill(rproc(h).creator);
    h
}
/// yj6 (FUNC_BLK_LAZY_ENV): a heap Proc is being made in frame `fr`: the
/// lazy `&blk` env slot of the enclosing method activation gets
/// block_escape(Frame.blk) so Proc#binding sees it. Walks block frames up
/// through stack procs (their creators are live); a heap proc on the way
/// already filled it when it was made, so dead frames are never touched.
pub fn blk_env_fill(mut fr: *mut Frame) {
    let mut guard = 0;
    while !fr.is_null() && guard < 10_000 {
        guard += 1;
        let f = unsafe { &*fr };
        if is_block_frame(f) {
            if !is_stack_proc(f.data) {
                return;
            }
            fr = rproc(f.data).creator;
            continue;
        }
        if f.meta.is_null() {
            return;
        }
        let mt = unsafe { &*f.meta };
        if mt.flags & jdruby_abi::FUNC_BLK_LAZY_ENV == 0 || !f.env.is_heap() || mt.param_names.is_null() || mt.env_names.is_null() || mt.params.block_slot < 0 {
            return;
        }
        let name = unsafe { *mt.param_names.add(mt.params.block_slot as usize) };
        let Some(k) = (0..mt.env_slots as usize).find(|&i| unsafe { *mt.env_names.add(i) } == name) else { return };
        let env = env_live(f.env);
        let slot = unsafe { (env.as_ptr() as *mut u8).add(ENV_SLOTS_OFFSET + 8 * k) as *mut Value };
        if unsafe { *slot }.is_nil() && !f.blk.is_nil() {
            let b = block_escape(f.blk);
            unsafe { *slot = b };
            wb(env, b);
        }
        return;
    }
}
/// Identity of a block for frame/creator comparisons (a stack proc that
/// escaped is the same block as its heap copy).
#[inline]
pub fn blk_id(v: Value) -> Value {
    if is_stack_proc(v) && rproc(v).extra.is_heap() { rproc(v).extra } else { v }
}

// ---- yj7: frame-resident Envs (stack envs) -----------------------------------------------
// An activation whose blocks are stack procs keeps its Env in its native
// frame (interp: after the register array, see interp run_code): same layout
// as a heap Env, header FL_STACK. Every heap object that would capture it
// (make_proc, block_escape, binding_of_frame, eval_data, jd_rt_env_new as a
// parent) calls `env_escape`: the chain is copied to heap Envs, and each
// frame copy gets ENV_FWD with the heap copy in its `class` word. Every env
// access goes through `env_live` (interp/baseline: one flags test, slow path
// jd_rt_env_fwd; tier 2: a select on ENV_FWD), so after materialisation
// nothing reads the frame copy. Heap Envs never have a frame Env parent.
// The word after the slots is a CHECK generation stamp (JDRUBY_STACK_PROC_CHECK=1:
// every access is verified against the live set; ENV_CK forces the slow path).
// JDRUBY_STACK_ENV=0 disables it.
/// Stack Env materialised: `class` holds the heap copy (kind-specific bit).
pub const ENV_FWD: u64 = 1 << 32;
/// Stack Env in CHECK mode: every access takes `jd_rt_env_fwd`.
pub const ENV_CK: u64 = 1 << 33;
/// Words of a stack Env buffer for `n` slots (header, parent, len, slots, stamp).
pub const fn stack_env_words(n: usize) -> usize {
    ENV_SLOTS_OFFSET / 8 + n + 1
}
static STACK_ENV: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub static STACK_ENV_MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static STACK_ENV_ESCAPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Stats: interpreter heap Envs by reason (0 switch off, 1 full_env, 2 large, 3 deopt, 4 kind).
pub static STACK_ENV_HEAP: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];
#[inline]
pub fn stack_env_heap_note(why: usize) {
    if STACK_STATS.load(std::sync::atomic::Ordering::Relaxed) {
        STACK_ENV_HEAP[why.min(4)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}
thread_local! {
    /// CHECK: address -> stamp of the live frame Envs.
    static ENV_LIVE: std::cell::RefCell<std::collections::HashMap<usize, u64>> = std::cell::RefCell::new(std::collections::HashMap::new());
}
/// Whether activations may keep their Env in the frame (needs stack procs).
#[inline]
pub fn stack_env_on() -> bool {
    match STACK_ENV.load(std::sync::atomic::Ordering::Relaxed) {
        2 => true,
        1 => false,
        _ => {
            let on = stack_proc_on() && std::env::var("JDRUBY_STACK_ENV").map_or(true, |v| v != "0");
            STACK_ENV.store(if on { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
            on
        }
    }
}
#[inline(always)]
pub fn is_stack_env(e: Value) -> bool {
    e.is_heap() && hdr(e).flags & FL_STACK != 0
}
/// Builds a stack Env for `n` slots in `buf` (`stack_env_words(n)` words).
/// # Safety
/// `buf` must stay valid and unmoved until `stack_env_exit`, and be scanned
/// by the GC (a native stack).
pub unsafe fn stack_env_make(buf: *mut Value, parent: Value, n: usize) -> Value {
    let h = buf as *mut EnvHead;
    let ck = STACK_CHECK.load(std::sync::atomic::Ordering::Relaxed);
    (*h).header.flags = Kind::Env as u64 | FL_STACK | if ck { ENV_CK } else { 0 };
    (*h).header.class = Value::FALSE;
    (*h).parent = env_live(parent);
    (*h).len = n as u64;
    let slots = buf.add(ENV_SLOTS_OFFSET / 8);
    for i in 0..n {
        *slots.add(i) = Value::NIL;
    }
    let v = Value::from_ptr(h as *mut Header);
    if ck {
        let g = STACK_GEN.with(|g| {
            let x = g.get();
            g.set((x as u32).wrapping_add(1).max(1) as u64);
            x
        });
        *slots.add(n) = Value(g);
        // one live Env per address: a frame Env of compiled code (no exit
        // call) is replaced when its stack slot is reused
        ENV_LIVE.with(|l| l.borrow_mut().insert(v.0 as usize, g));
    }
    if STACK_STATS.load(std::sync::atomic::Ordering::Relaxed) {
        STACK_ENV_MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    v
}
fn env_stamp_slot(e: Value) -> *mut Value {
    unsafe { (e.as_ptr() as *mut u8).add(ENV_SLOTS_OFFSET + 8 * (*(e.as_ptr() as *const EnvHead)).len as usize) as *mut Value }
}
/// End of the activation owning stack Env `e` (CHECK: unregister + poison).
#[inline]
pub fn stack_env_exit(e: Value) {
    if hdr(e).flags & ENV_CK != 0 {
        let s = env_stamp_slot(e);
        let g = unsafe { (*s).0 };
        ENV_LIVE.with(|l| {
            let mut l = l.borrow_mut();
            if l.get(&(e.0 as usize)) == Some(&g) {
                l.remove(&(e.0 as usize));
            }
        });
        unsafe { *s = Value(0) };
    }
}
#[cold]
#[inline(never)]
fn env_check(e: Value) {
    let g = unsafe { (*env_stamp_slot(e)).0 };
    let ok = g != 0 && ENV_LIVE.with(|l| l.borrow().get(&(e.0 as usize)) == Some(&g));
    if !ok {
        eprintln!("JDRUBY_STACK_PROC_CHECK: use of a stack Env after its frame returned ({:#x}, stamp {})", e.0, g);
        eprintln!("{}", std::backtrace::Backtrace::force_capture());
        std::process::abort();
    }
}
/// Slow path of an env access (ENV_FWD or ENV_CK set): the Env to use.
#[no_mangle]
pub extern "C" fn jd_rt_env_fwd(e: Value) -> Value {
    let f = hdr(e).flags;
    if f & ENV_CK != 0 {
        env_check(e);
    }
    if f & ENV_FWD != 0 { hdr(e).class } else { e }
}
/// The Env to read/write for env pointer `e` (follows a materialised frame Env).
#[inline(always)]
pub fn env_live(e: Value) -> Value {
    if e.is_heap() && hdr(e).flags & (ENV_FWD | ENV_CK) != 0 { jd_rt_env_fwd(e) } else { e }
}
/// THE Env materialisation: heap Env for `e` (identity for heap Envs and
/// non-Envs); the frame chain is copied once and forwarded.
pub fn env_escape(e: Value) -> Value {
    if !is_stack_env(e) {
        return e;
    }
    let e = env_live(e);
    if !is_stack_env(e) {
        return e;
    }
    let parent = env_escape(unsafe { (*(e.as_ptr() as *const EnvHead)).parent });
    unsafe { (*(e.as_ptr() as *mut EnvHead)).parent = parent };
    let n = unsafe { (*(e.as_ptr() as *const EnvHead)).len };
    let h = unsafe { crate::entry::jd_rt_env_new(std::ptr::null_mut(), parent, n) };
    unsafe {
        let src = (e.as_ptr() as *const u8).add(ENV_SLOTS_OFFSET) as *const Value;
        let dst = (h.as_ptr() as *mut u8).add(ENV_SLOTS_OFFSET) as *mut Value;
        for i in 0..n as usize {
            let v = *src.add(i);
            *dst.add(i) = v;
            wb(h, v);
        }
        let hd = e.as_ptr() as *mut Header;
        (*hd).class = h;
        (*hd).flags |= ENV_FWD;
    }
    STACK_ENV_ESCAPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    h
}

/// `data` for compiled eval code: a Proc-layout object whose env is the
/// binding's innermost env (`nil` = none), with `self_`, the lexical scope
/// `cref` (nil = the current frame's cref) and the home method/block of the
/// current frame, so `def`, constants and `yield` resolve like in the caller.
pub fn eval_data(th: &mut Thread, env: Value, self_: Value, cref: Value) -> Value {
    let fr = th.frame();
    let cref = if cref.is_nil() { cref_of(fr) } else { cref };
    let home_me = frame_me(fr);
    let outer_blk = block_escape(frame_block(fr));
    let env = env_escape(env);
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
    let src = block_escape(src);
    // A scope with no captured locals has no Env allocation. Give its
    // copies a shared identity so Proc#== can still distinguish separate
    // activations of the same closure without keeping the original alive.
    if rproc(src).env.is_nil() && rproc(src).native.is_none() && rproc(src).extra.is_nil() {
        static NEXT_ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
        rproc(src).extra = Value::fixnum(NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    }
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
    if kw && crate::args::is_kwflat(args) && !proc_kwflat_ok(rproc(p)) {
        // al2: flat keywords (`yield k: v`) reach only a compiled block body
        // with keyword params (bind_args); others get the Hash
        let _g = root_scope();
        let (v, k) = crate::args::kwflat_to_args(th, args)?;
        return call_proc_full(th, p, self_, &v, blk, k, _me);
    }
    if let Some(v) = if kw { r2k_mark(args, kw, p) } else { None } {
        let _g = root_scope();
        root_all(&v);
        return call_proc_full(th, p, self_, &v, blk, false, _me);
    }
    stack_proc_verify(p);
    let pr = rproc(p);
    // yj7: a frame block passed to a proc: kept only by a proc body
    // without a block parameter (it can reach it through binding / Proc.new
    // only, which escape); native procs and &b bodies get the heap copy
    let blk = if is_stack_proc(blk) && !proc_blk_ok(pr) {
        STACK_PROC_CALL_ESC.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        block_escape(blk)
    } else {
        blk
    };
    if let Some(nf) = pr.native {
        crate::cpx::bump(crate::cpx::C::call_proc_native);
        th.kw = kw;
        return in_rust(th, |th| nf(th, p, args, blk));
    }
    crate::cpx::bump(crate::cpx::C::call_proc);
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
    sched_tick(th)?;
    // cpx2: a builtin yielding to a compiled block (9.5k per Rails request;
    // Array#each spent 75 instructions per element in yield1 + call_proc_full):
    // the plain case of call_proc_full (a Proc with code, no keywords, no
    // block argument) inline, one call. `JDRUBY_YIELD_LEAN=0`: off.
    if blk.is_heap() && is_proc(blk) && yield_lean() {
        let pr = rproc(blk);
        if let (None, Some(code)) = (pr.native, pr.code) {
            if !STACK_CHECK.load(std::sync::atomic::Ordering::Relaxed) && stack_ok(th) {
                crate::cpx::bump(crate::cpx::C::call_proc);
                th.kw = false;
                let self_ = pr.self_;
                let r = in_compiled(th, |th| unsafe { code(th.head_ptr(), self_, args.len(), args.as_ptr(), Value::NIL, blk) });
                if !r.is_undef() {
                    return Ok(r);
                }
                return yield_undef(th, blk);
            }
        }
    }
    call_proc(th, blk, args, Value::NIL)
}
/// A block body returned UNDEF: the tail of [`call_proc_full`].
#[cold]
fn yield_undef(th: &mut Thread, p: Value) -> R {
    if let Some(t) = pending_throw(th) {
        if (t.target_proc == p && (t.kind == THROW_RETURN || t.kind == THROW_BREAK)) || (t.kind == THROW_NEXT && t.target_proc.is_nil()) {
            let v = t.val;
            th.head.pending = Value::NIL;
            return Ok(v);
        }
    }
    Err(Exc)
}
fn yield_lean() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static V: AtomicU8 = AtomicU8::new(0);
    match V.load(Relaxed) {
        0 => {
            let on = std::env::var("JDRUBY_YIELD_LEAN").map_or(true, |v| v != "0");
            V.store(1 + on as u8, Relaxed);
            on
        }
        v => v == 2,
    }
}
#[inline]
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
// yj2: global super target cache (cls, me, method_serial, gc epoch) -> next.
// Cleared logically by every GC (weak callback bumps SUPER_EPOCH): a dead
// class or method entry can not be matched after its address is reused.
// Kill switch JDRUBY_SUPER_CACHE=0.
const SUPER_N: usize = 1024;
struct SuperCache(std::cell::UnsafeCell<[[u64; 5]; SUPER_N]>);
unsafe impl Sync for SuperCache {}
static SUPER_CACHE: SuperCache = SuperCache(std::cell::UnsafeCell::new([[0; 5]; SUPER_N]));
static SUPER_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
unsafe fn super_weak(_cx: &jdruby_gc::WeakCtx) {
    SUPER_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
fn super_cache_on() -> bool {
    static E: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *E.get_or_init(|| {
        let on = std::env::var("JDRUBY_SUPER_CACHE").map_or(true, |v| v != "0");
        if on {
            jdruby_gc::add_weak_callback(super_weak);
        }
        on
    })
}
fn super_cached(cls: Value, me: Value) -> Option<Value> {
    if !super_cache_on() {
        return find_super_method(cls, me);
    }
    let ep = SUPER_EPOCH.load(std::sync::atomic::Ordering::Relaxed);
    let ser = vm().method_serial;
    let i = ((cls.0 >> 3) ^ (me.0 >> 4) ^ (me.0 >> 13)) as usize & (SUPER_N - 1);
    // Ruby code runs on one OS thread at a time (scheduler), the GC only bumps the epoch
    let e = unsafe { &mut (*SUPER_CACHE.0.get())[i] };
    if e[0] == cls.0 && e[1] == me.0 && e[2] == ser && e[3] == ep {
        crate::cpx::bump(crate::cpx::C::super_cache_hit);
        return Some(Value(e[4]));
    }
    crate::cpx::bump(crate::cpx::C::super_cache_miss);
    let r = find_super_method(cls, me);
    if let Some(m) = r {
        *e = [cls.0, me.0, ser, ep, m.0];
    }
    r
}
/// find_method_refined (class.rs) after the current method's owner.
fn super_refined_after(cls: Value, current: Value, name: Value, refs: Value) -> Option<Value> {
    let r = expand_refs(refs);
    let anc: Vec<Value> = ancestors(cls).to_vec();
    let start = super_start(&anc, current).unwrap_or(0);
    for (pos, &a) in anc.iter().enumerate().skip(start) {
        let mut i = r.len() & !1;
        while i >= 2 {
            i -= 2;
            if r[i] == a {
                for &m in ancestors(r[i + 1]).to_vec().iter() {
                    if let Some(&me) = cdata(m).mtable.get(&name.0) {
                        return if rme(me).kind == MeKind::Undef { None } else { Some(me) };
                    }
                }
            }
        }
        if let Some(&me) = cdata(a).mtable.get(&name.0) {
            return method_at(&anc, pos, me);
        }
    }
    None
}
fn super_fast_on() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("JDRUBY_SUPER_FAST").as_deref() != Ok("0"))
}
/// cpx: `super` without splat, keywords or `&blk`, while no refinement exists
/// in the process: the cached next method is invoked with the caller's own
/// argument slice (no root list push, no flag fixing). `None` = take
/// [`super_call`] (not in a method, refinements, cache miss, method_missing).
/// Only for callers whose `args` live in a scanned frame (compiled code).
/// Kill switch `JDRUBY_SUPER_FAST=0`. ~5.5k supers per Rails request.
#[inline]
pub fn super_fast(th: &mut Thread, fr: *mut Frame, args: &[Value], blk: Value) -> Option<R> {
    if refinements_on() || !super_fast_on() || !super_cache_on() {
        return None;
    }
    let me = frame_me(fr);
    if !is_internal(me, INT_ME) {
        return None;
    }
    let self_ = unsafe { (*fr).self_ };
    let cls = class_of(self_);
    // the hit half of super_cached (a miss goes through super_call, which fills it)
    let ep = SUPER_EPOCH.load(std::sync::atomic::Ordering::Relaxed);
    let i = ((cls.0 >> 3) ^ (me.0 >> 4) ^ (me.0 >> 13)) as usize & (SUPER_N - 1);
    let e = unsafe { &(*SUPER_CACHE.0.get())[i] };
    if !(e[0] == cls.0 && e[1] == me.0 && e[2] == vm().method_serial && e[3] == ep) {
        return None;
    }
    let next = Value(e[4]);
    crate::cpx::bump(crate::cpx::C::super_plain);
    crate::cpx::bump(crate::cpx::C::super_cache_hit);
    let blk = if blk.is_nil() { frame_block(fr) } else { blk };
    Some(invoke(th, self_, next, args, blk, false))
}

/// cpx2 `JDRUBY_SUPER_SITE=0`: tier-2 `super` sites ignore their site cache.
fn super_site_on() -> bool {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static V: AtomicU8 = AtomicU8::new(0);
    match V.load(Relaxed) {
        0 => {
            let on = std::env::var("JDRUBY_SUPER_SITE").map_or(true, |v| v != "0");
            V.store(1 + on as u8, Relaxed);
            on
        }
        v => v == 2,
    }
}
/// cpx2: plain `super` from tier-2 code with a per-site cache
/// `[class of self, method serial + (super epoch << 32), current method
/// entry, next method entry]` (the epoch changes at every collection, as
/// for the global super cache: a freed class's address may be reused).
/// A hit on a compiled next method calls its code directly: no hash probe,
/// no `invoke` (docs/adr/0008: 393 -> ~60 instructions per super). The
/// caller runs compiled code (rooting off), its `args` live in a scanned
/// frame. `None` = take [`super_fast`] / [`super_call`].
#[inline]
pub fn super_site(th: &mut Thread, fr: *mut Frame, args: &[Value], blk: Value, cache: *mut CallCache) -> Option<R> {
    if cache.is_null() || refinements_on() || !super_site_on() {
        return None;
    }
    let f = unsafe { &*fr };
    let me = if is_block_frame(f) {
        rproc(f.data).home_me
    } else {
        f.data
    };
    let self_ = f.self_;
    let cls = class_of(self_);
    let key = vm().method_serial.wrapping_add(SUPER_EPOCH.load(std::sync::atomic::Ordering::Relaxed) << 32);
    let cc = unsafe { &mut *cache };
    if !(cc.words[0] == cls.0 && cc.words[1] == key && cc.words[2] == me.0) {
        // fill from the global super cache (a miss there goes through
        // super_call, which fills it; the site fills on the next call)
        if !super_fast_on() || !super_cache_on() || !is_internal(me, INT_ME) {
            return None;
        }
        let ep = SUPER_EPOCH.load(std::sync::atomic::Ordering::Relaxed);
        let i = ((cls.0 >> 3) ^ (me.0 >> 4) ^ (me.0 >> 13)) as usize & (SUPER_N - 1);
        let e = unsafe { &(*SUPER_CACHE.0.get())[i] };
        if !(e[0] == cls.0 && e[1] == me.0 && e[2] == vm().method_serial && e[3] == ep) {
            return None;
        }
        cc.words = [cls.0, key, me.0, e[4]];
    }
    let next = Value(cc.words[3]);
    let blk = if blk.is_nil() { if is_block_frame(f) { rproc(f.data).outer_blk } else { f.blk } } else { blk };
    let m = rme(next);
    if m.kind != MeKind::Compiled || is_stack_proc(self_) || (is_stack_proc(blk) && !blk_ok(next)) || !stack_ok(th) {
        return Some(invoke(th, self_, next, args, blk, false));
    }
    th.kw = false;
    let code = direct_fn(next);
    let r = unsafe { code(th.head_ptr(), self_, args.len(), args.as_ptr(), blk, next) };
    if r.is_undef() {
        crate::exc::fix_dead_break(th);
    }
    Some(chk(r))
}

/// compat12: bare `super` in a define_method body (vm_super_outside / zsuper in bmethod).
pub fn zsuper_bmethod_check(th: &mut Thread, me: Value, flags: u64) -> R<()> {
    if flags & CALL_ZSUPER != 0 && is_internal(me, INT_ME) && rme(me).kind == MeKind::Bmethod {
        return Err(th.runtime_error("implicit argument passing of super from method defined by define_method() is not supported. Specify all arguments explicitly."));
    }
    Ok(())
}
pub fn super_call(th: &mut Thread, fr: *mut Frame, args: &[Value], blk: Value, flags: u64) -> R {
    let me = frame_me(fr);
    if !is_internal(me, INT_ME) {
        return Err(th.runtime_error("super called outside of method"));
    }
    zsuper_bmethod_check(th, me, flags)?;
    let self_ = unsafe { (*fr).self_ };
    let name = rme(me).orig_name;
    // `super(&nil)` passes no block; only an absent block argument inherits
    let blk = if blk.is_nil() && flags & CALL_BLOCK_PASS == 0 { frame_block(fr) } else { blk };
    let blk = if flags & CALL_BLOCK_PASS != 0 { to_block(th, blk)? } else { blk };
    let owner = rme(me).owner;
    crate::cpx::bump(if flags & (CALL_SPLAT | CALL_BLOCK_PASS | CALL_KWARGS) == 0 { crate::cpx::C::super_plain } else { crate::cpx::C::super_flagged });
    // yj2: the splat case owns a Vec; plain args are borrowed (no copy per super)
    let spl: Vec<Value>;
    let (args_v, flags): (&[Value], u64) = if flags & CALL_SPLAT != 0 && !args.is_empty() && is_array(args[0]) {
        let mut v = ary(args[0]).clone();
        v.extend_from_slice(&args[1..]);
        let _g = root_scope();
        root_all(&v);
        let f = r2k_splat(&mut v, flags);
        root_all(&v);
        let f = fix_kw_flag(&v, f);
        spl = v;
        (&spl, f)
    } else {
        (args, fix_kw_flag(args, flags))
    };
    // splatted elements live only in this Vec if the callee mutates the array
    let _g = root_scope();
    root_all(args_v);
    let (a, flags) = strip_empty_kw(args_v, flags);
    let next = match refinement_target(owner) {
        // super in a refined method: the refinement's included modules, then the
        // refined class's own method, then its ancestors
        Some(t) => refined_super(class_of(self_), owner, t, name),
        None => {
            // compat3: refinements active at the super site apply to the ancestors after
            // `owner` (CRuby: `using R` + a subclass method's super reaches R's refined
            // superclass method); no using in scope = the cached plain lookup
            let refs = if refinements_on() { site_refs(th) } else { Value::NIL };
            if refs.truthy() {
                super_refined_after(class_of(self_), me, name, refs)
            } else {
                super_cached(class_of(self_), me)
            }
        }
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
        if !fr.is_null() && is_block_frame(unsafe { &*fr }) {
            let p = rproc(unsafe { (*fr).data });
            if !p.home_meta.is_null() && unsafe { (*p.home_meta).kind } == FuncKind::Eval && p.home_me.is_nil() {
                return Err(th.raise(vm().c.syntax_error, "Invalid yield"));
            }
        }
        return Err(th.raise(vm().c.local_jump_error, "no block given (yield)"));
    }
    crate::cpx::bump(if flags & (CALL_SPLAT | CALL_KWARGS) == 0 { crate::cpx::C::yield_plain } else { crate::cpx::C::yield_flagged });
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
