//! Every `jd_rt_*` entry point from `jdruby_abi::RT_FNS`, `rt_symbols()` for
//! the JIT, and `run_main`.
use crate::*;

#[inline(always)]
fn t<'a>(th: *mut ThreadHead) -> &'a mut Thread {
    Thread::from_head(th)
}
#[inline(always)]
unsafe fn sl<'a>(argv: *const Value, argc: usize) -> &'a [Value] {
    if argc == 0 || argv.is_null() { &[] } else { std::slice::from_raw_parts(argv, argc) }
}

// ---- module setup / calls -----------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn jd_rt_intern(ptr: *const u8, len: usize) -> Value {
    intern_bytes(sl8(ptr, len))
}
pub static ENCODING_INDEX: std::sync::OnceLock<fn(&str) -> Option<u64>> = std::sync::OnceLock::new();
#[no_mangle]
pub unsafe extern "C" fn jd_rt_intern_encoded(ptr: *const u8, len: usize, enc: *const u8, enc_len: usize) -> Value {
    let name = std::str::from_utf8(sl8(enc, enc_len)).unwrap_or("");
    let idx = ENCODING_INDEX.get().and_then(|lookup| lookup(name)).unwrap_or(ENC_BINARY);
    intern_bytes_enc(sl8(ptr, len), idx)
}
unsafe fn sl8<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if n == 0 || p.is_null() { &[] } else { std::slice::from_raw_parts(p, n) }
}

#[no_mangle]
pub unsafe extern "C" fn jd_rt_send(th: *mut ThreadHead, recv: Value, name: Value, argc: usize, argv: *const Value, blk: Value, flags: u64, cache: *mut CallCache) -> Value {
    let th = t(th);
    let args = sl(argv, argc);
    if crate::cpx::stats_on() {
        use crate::cpx::{bump, C};
        let f = flags & (CALL_SPLAT | CALL_BLOCK_PASS | CALL_KWARGS);
        bump(if f == 0 {
            if recv.is_heap() { C::send_plain_heap } else { C::send_plain_imm }
        } else if f == CALL_KWARGS {
            C::send_kw
        } else if f == CALL_SPLAT {
            C::send_splat
        } else if f == CALL_BLOCK_PASS {
            C::send_blockpass
        } else if f == CALL_KWARGS | CALL_SPLAT {
            C::send_kw_splat
        } else if f == CALL_KWARGS | CALL_BLOCK_PASS {
            C::send_kw_blockpass
        } else {
            C::send_other_flags
        });
    }
    if flags & (CALL_SPLAT | CALL_BLOCK_PASS | CALL_KWARGS) == 0 {
        unr(dispatch(th, recv, name, args, blk, flags, cache))
    } else {
        unr(send_flags(th, recv, name, args, blk, flags, cache))
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_super(th: *mut ThreadHead, fr: *mut Frame, argc: usize, argv: *const Value, blk: Value, flags: u64) -> Value {
    let th = t(th);
    let args = sl(argv, argc);
    if flags & CALL_ZSUPER != 0 && !fr.is_null() {
        let me = frame_me(fr);
        if zsuper_bmethod_check(th, me, flags).is_err() {
            return Value::UNDEF;
        }
        if !(*fr).meta.is_null() && (*(*fr).meta).kind == FuncKind::Eval && is_proc((*fr).data) && is_internal(me, INT_ME) {
            let binding = rproc((*fr).data).extra;
            if binding_payload(binding).is_some() {
                return unr(eval_super(th, fr, binding, me, blk, flags));
            }
        }
    }
    // cpx: plain `super(a, b)` / bare `super` from compiled code (the
    // arguments live in the caller's frame, which the GC scans)
    if flags & (CALL_SPLAT | CALL_BLOCK_PASS | CALL_KWARGS) == 0 {
        if let Some(r) = super_fast(th, fr, args, blk) {
            return unr(r);
        }
    }
    unr(super_call(th, fr, args, blk, flags))
}
/// cpx2: `super` from tier-2 code with its per-site cache (call.rs `super_site`).
#[no_mangle]
pub unsafe extern "C" fn jd_rt_super_cc(th: *mut ThreadHead, fr: *mut Frame, argc: usize, argv: *const Value, blk: Value, flags: u64, cache: *mut CallCache) -> Value {
    if flags & (CALL_SPLAT | CALL_BLOCK_PASS | CALL_KWARGS | CALL_ZSUPER) == 0 {
        if let Some(r) = super_site(t(th), fr, sl(argv, argc), blk, cache) {
            return unr(r);
        }
    }
    jd_rt_super(th, fr, argc, argv, blk, flags)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_yield(th: *mut ThreadHead, fr: *mut Frame, argc: usize, argv: *const Value, flags: u64) -> Value {
    unr(yield_frame(t(th), fr, sl(argv, argc), flags))
}
/// cpx2 direct yield: compiled code called block body `p` itself and got
/// UNDEF: the tail of `call_proc_full` (a break/return/next aimed at `p`
/// yields its value; anything else stays pending and UNDEF propagates).
#[no_mangle]
pub unsafe extern "C" fn jd_rt_yield_ret(th: *mut ThreadHead, p: Value) -> Value {
    let th = t(th);
    if let Some(tw) = crate::exc::pending_throw(th) {
        if (tw.target_proc == p && (tw.kind == THROW_RETURN || tw.kind == THROW_BREAK)) || (tw.kind == THROW_NEXT && tw.target_proc.is_nil()) {
            let v = tw.val;
            th.head.pending = Value::NIL;
            return v;
        }
    }
    Value::UNDEF
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_make_proc(_th: *mut ThreadHead, fr: *mut Frame, code: JdFn, meta: *const FuncMeta, env: Value, is_lambda: u64) -> Value {
    make_proc(fr, code, meta, env, is_lambda != 0)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_bind_args(th: *mut ThreadHead, fr: *mut Frame, meta: *const FuncMeta, argc: usize, argv: *const Value, locals: *mut Value) -> Value {
    let th = t(th);
    let kw = th.take_kw();
    if crate::cpx::stats_on() {
        use crate::cpx::{bump, C};
        let ps = &(*meta).params;
        let accepts_kw = ps.kw_count > 0 || ps.kwrest_slot >= 0;
        let (req, opt) = (ps.req as usize, ps.opt as usize);
        bump(if kw && accepts_kw {
            C::bind_kw_passed
        } else if accepts_kw {
            C::bind_kw_accept_nokw
        } else if ps.rest_slot >= 0 {
            C::bind_rest
        } else if ps.post > 0 {
            C::bind_post
        } else if !kw && argc >= req && argc <= req + opt {
            C::bind_fast
        } else if (*meta).kind == FuncKind::Block {
            C::bind_autosplat
        } else {
            C::bind_other
        });
    }
    // al2: an ArgumentError raised while binding reports the def line (CRuby);
    // tier-2 frames have no line yet at this point
    let line0 = if fr.is_null() { 0 } else { std::mem::replace(&mut (*fr).line, (*meta).line) };
    match bind_args(th, fr, &*meta, sl(argv, argc), kw, locals) {
        Ok(()) => {
            if !fr.is_null() {
                (*fr).line = line0;
            }
            Value::NIL
        }
        Err(_) => Value::UNDEF,
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_arity_error(th: *mut ThreadHead, _fr: *mut Frame, argc: u64, expected: u64) -> Value {
    let th = t(th);
    raise_argc(th, argc as usize, expected as usize, expected as isize);
    Value::UNDEF
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_poll(th: *mut ThreadHead) -> Value {
    // bit 0 (INTERRUPT_GC) is owned by JDGC; bit 1 is the green-thread time slice
    jdruby_gc::safepoint(th);
    if (*th).interrupt & crate::sched::INTERRUPT_TIMESLICE != 0 {
        let t = Thread::from_head(th);
        if crate::sched::sched_tick_slow(t).is_err() {
            return Value::UNDEF;
        }
    }
    Value::NIL
}
/// Stable pointer to the global method serial (CallCache words[1] check).
#[no_mangle]
pub unsafe extern "C" fn jd_rt_method_serial(_th: *mut ThreadHead) -> *const u64 {
    &vm().method_serial
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_write_barrier(obj: *mut Header, new: Value) {
    jdruby_gc::write_barrier(obj, new)
}
/// Slot-aware barrier: `new` was stored into `*slot`, an element of `obj`
/// (for an Array: a slot of its element storage). Large element storage is
/// card-marked, so the collector rescans only the 512-byte card of the slot
/// instead of the whole array. Other objects: same as `jd_rt_write_barrier`.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_write_barrier_slot(obj: *mut Header, slot: *mut Value, new: Value) {
    if !new.is_heap() {
        return;
    }
    if (*obj).kind_bits() == Kind::Array as u8 {
        let v = &rary(Value::from_ptr(obj)).v;
        let i = (slot as usize).wrapping_sub(v.as_ptr() as usize) / 8;
        if i < v.capacity() {
            v.set_barrier(i, new);
            return;
        }
    }
    jdruby_gc::write_barrier(obj, new)
}

// ---- environments --------------------------------------------------------------
thread_local! {
    static MAIN_ENV_OWNER: std::cell::Cell<*const FuncMeta> = const { std::cell::Cell::new(std::ptr::null()) };
}
/// Attach the main script's freshly initialized locals to the existing
/// TOPLEVEL_BINDING. Its earlier dynamic locals (from -r files) remain
/// visible, and all references to the binding share the same live slots.
#[cold]
unsafe fn attach_main_env(th: *mut ThreadHead, env: Value) {
    let fr = (*th).frame;
    let meta = MAIN_ENV_OWNER.with(|p| p.get());
    if meta.is_null() || fr.is_null() || (*fr).meta != meta {
        return;
    }
    MAIN_ENV_OWNER.with(|p| p.set(std::ptr::null()));
    let Some(b) = const_get_own(vm().c.object, intern("TOPLEVEL_BINDING")) else { return };
    let Some(payload) = binding_payload(b) else { return };
    if payload.env.is_heap() {
        (*(env.as_ptr() as *mut EnvHead)).parent = payload.env;
        wb(env, payload.env);
    }
    payload.svar = fr;
    payload.top_level_return = true;
    payload.cref = vm().top_cref;
    wb(b, payload.cref);
    binding_adopt(b, env, meta);
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_env_new(th: *mut ThreadHead, parent: Value, n: u64) -> Value {
    // yj7: a heap Env never has a frame Env parent
    let parent = crate::call::env_escape(parent);
    let env = env_heap(parent, n);
    if parent.is_nil() && !th.is_null() && MAIN_ENV_OWNER.with(|p| !p.get().is_null()) {
        attach_main_env(th, env);
    }
    env
}
/// yj7: Env for compiled code: in the frame buffer `buf` when stack Envs are on.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_env_frame(th: *mut ThreadHead, buf: *mut Value, parent: Value, n: u64) -> Value {
    if crate::call::stack_env_on() {
        return crate::call::stack_env_make(buf, parent, n as usize);
    }
    jd_rt_env_new(th, parent, n)
}
unsafe fn env_heap(parent: Value, n: u64) -> Value {
    let v = alloc_raw(ENV_SLOTS_OFFSET + 8 * n as usize, Kind::Env, Value::FALSE);
    let e = &mut *(v.as_ptr() as *mut EnvHead);
    e.parent = parent;
    e.len = n;
    let slots = (v.as_ptr() as *mut u8).add(ENV_SLOTS_OFFSET) as *mut Value;
    for i in 0..n as usize {
        *slots.add(i) = Value::NIL;
    }
    v
}

// ---- variables -------------------------------------------------------------------
// SlotCache for ivars: words[0] = receiver class (hdr.class), words[1] =
// ivar index + 1 (0 = empty). For receivers that are not `Kind::Object`
// words[0] = class | 1, so the compiled inline check (class == words[0] &&
// idx < flags >> 32, see `obj_inline_cap`) never hits for them.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_ivar_get(th: *mut ThreadHead, self_: Value, name: Value, cache: *mut SlotCache) -> Value {
    // compat12: a class/module ivar holding an unshareable value, read from a non-main
    // Ractor (classes never take the compiled inline path: their cache key has bit 0)
    if crate::vm::ractor_seen() && current_ractor_id() != 1 {
        if is_class_or_module(self_) {
            let v = ivar_get(self_, name);
            if crate::vm::ractor_iso_check(t(th), 3, self_, name, v).is_err() {
                return Value::UNDEF;
            }
            return v;
        }
        if ractor_ivar_check(t(th), self_, name).is_err() {
            return Value::UNDEF;
        }
    }
    if self_.is_heap() && !cache.is_null() {
        let c = &mut *cache;
        let key = ivar_cache_key(self_);
        if c.words[0] == key && c.words[1] != 0 {
            return match ivar_slot(self_, (c.words[1] - 1) as usize) {
                Some(v) if !v.is_undef() => *v,
                _ => Value::NIL,
            };
        }
        let k = kind_of_heap(self_);
        if k != Kind::Env as u8 && k != Kind::Internal as u8 {
            let i = iv_index(real_class(hdr(self_).class), name);
            c.words = [key, i as u64 + 1];
        }
    }
    ivar_get(self_, name)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_ivar_set(th: *mut ThreadHead, self_: Value, name: Value, val: Value, cache: *mut SlotCache) -> Value {
    if ractor_ivar_check(t(th), self_, name).is_err() {
        return Value::UNDEF;
    }
    if self_.is_heap() && !hdr(self_).is_frozen() && !cache.is_null() {
        let c = &mut *cache;
        let key = ivar_cache_key(self_);
        if c.words[0] == key && c.words[1] != 0 {
            ivar_set_idx(self_, (c.words[1] - 1) as usize, val);
            return val;
        }
        let k = kind_of_heap(self_);
        if k != Kind::Env as u8 && k != Kind::Internal as u8 {
            let i = iv_index(real_class(hdr(self_).class), name);
            c.words = [key, i as u64 + 1];
            ivar_set_idx(self_, i as usize, val);
            return val;
        }
    }
    match ivar_set(t(th), self_, name, val) {
        Ok(()) => val,
        Err(_) => Value::UNDEF,
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_gvar_get(th: *mut ThreadHead, name: Value) -> Value {
    unr(gvar_get(t(th), name))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_gvar_set(th: *mut ThreadHead, name: Value, val: Value) -> Value {
    unr(gvar_set(t(th), name, val))
}
fn cvar_base(fr: *mut Frame) -> Value {
    let mut c = cref_of(fr);
    // class variables skip singleton-class crefs... and blocks use the method cref
    loop {
        let k = rcref(c).klass;
        if !cdata(k).singleton || rcref(c).parent.is_nil() {
            return k;
        }
        c = rcref(c).parent;
    }
}
/// `@@x` with the top-level cref (main script / toplevel eval): CRuby raises.
fn cvar_toplevel(fr: *mut Frame) -> bool {
    let mut c = cref_of(fr);
    loop {
        let k = rcref(c).klass;
        if !cdata(k).singleton || rcref(c).parent.is_nil() {
            return k == vm().c.object && rcref(c).parent.is_nil();
        }
        c = rcref(c).parent;
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_cvar_get(th: *mut ThreadHead, fr: *mut Frame, name: Value) -> Value {
    let th = t(th);
    let k = cvar_base(fr);
    if cvar_toplevel(fr) {
        th.raise(vm().c.runtime_error, "class variable access from toplevel");
        return Value::UNDEF;
    }
    match cvar_lookup_checked(th, k, name) {
        Err(_) => Value::UNDEF,
        Ok(Some((owner, v))) => {
            // compat11: non-main Ractors can not read unshareable class variables
            if crate::vm::ractor_seen() && crate::vm::ractor_iso_check(th, 0, owner, name, v).is_err() {
                return Value::UNDEF;
            }
            v
        }
        Ok(None) => {
            raise_name_error(th, format!("uninitialized class variable {} in {}", sym_str(name), class_name(k)), name, k);
            Value::UNDEF
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_cvar_set(th: *mut ThreadHead, fr: *mut Frame, name: Value, val: Value) -> Value {
    let k = cvar_base(fr);
    if cvar_toplevel(fr) {
        t(th).raise(vm().c.runtime_error, "class variable access from toplevel");
        return Value::UNDEF;
    }
    if is_frozen(k) {
        raise_frozen(t(th), k);
        return Value::UNDEF;
    }
    if cvar_lookup_checked(t(th), k, name).is_err() {
        return Value::UNDEF;
    }
    cvar_set(k, name, val);
    val
}

/// The cref that constants are looked up in / defined in: crefs pushed by
/// instance_eval/class_eval/instance_exec BLOCKS are skipped (CRuby CREF_PUSHED_BY_EVAL);
/// the string forms (`instance_eval("X = 1")`) are real crefs.
pub fn const_cref(fr: *mut Frame) -> Value {
    let mut c = cref_of(fr);
    while c.truthy() && rcref(c).eval_block && rcref(c).parent.truthy() {
        c = rcref(c).parent;
    }
    c
}
/// Lexical constant lookup (cref chain, then ancestors, then Object, autoload, const_missing).
pub fn const_get_lexical(th: &mut Thread, fr: *mut Frame, name: Value) -> R {
    resolve_lexical(th, fr, name).map(|x| x.0)
}

/// Only table hits can be cached. An arbitrary result of const_missing
/// has no corresponding constant table entry keeping it alive.
fn resolved_constant(th: &mut Thread, owner: Value, name: Value, v: Value) -> R<(Value, bool)> {
    if cdata(owner).deprecated_const(name) {
        // Warning.warn can run Ruby, remove the constant and force a GC.
        let _g = root_scope();
        root(v);
        const_warn_if_deprecated(th, owner, name)?;
    }
    Ok((v, true))
}

fn resolve_lexical(th: &mut Thread, fr: *mut Frame, name: Value) -> R<(Value, bool)> {
    let cref = const_cref(fr);
    let mut c = cref;
    while c.truthy() && rcref(c).parent.truthy() {
        if !rcref(c).eval_block {
            let scope = rcref(c);
            let mut k = scope.klass;
            if scope.eval_receiver && const_get_own(k, name).is_none() && !cdata(k).autoload.contains_key(&name.0) {
                k = real_class(k);
            }
            if let Some(v) = const_get_own(k, name) {
                if autoloads_active() && autoload_in_progress_elsewhere(k, name) {
                    autoload_wait_visible(th, k, name)?;
                    return resolve_lexical(th, fr, name);
                }
                return resolved_constant(th, k, name, v);
            }
            // another thread runs this autoload: wait for it, then look up again (CRuby's
            // autoload lock; the check used to sit under `!autoload_in_progress`, which is
            // false then, so other threads went on outward and got NameError: compat4,
            // bench/cg27_autoload_race.rb, app_flow StatementCache)
            if cdata(k).autoload.contains_key(&name.0) && autoload_in_progress_elsewhere(k, name) {
                autoload_wait_visible(th, k, name)?;
                return resolve_lexical(th, fr, name);
            }
            if cdata(k).autoload.contains_key(&name.0) && !autoload_in_progress(k, name) {
                // CRuby rb_const_lookup: an autoload that did not define the constant in
                // this scope leaves it undefined here; the lookup goes on (outer scopes,
                // then the ancestors of the cref class: "declared in parent, defined in
                // current")
                if let Some(v) = autoload_load(th, k, name)? {
                    return Ok((v, false));
                }
            }
        }
        c = rcref(c).parent;
    }
    let k = rcref(cref).klass;
    resolve_const_in(th, k, name, false)
}
/// Runs the autoload registered in `owner` for `name` (CRuby rb_autoload_load):
/// `Kernel#require` of its path (so RubyGems/zeitwerk see it) unless the constant is
/// being autoloaded right now or its feature is already provided / being required —
/// then the constant counts as undefined, which lets `class X` in the file being
/// loaded define it. Returns the constant's value afterwards, if any.
pub fn autoload_load(th: &mut Thread, owner: Value, name: Value) -> R<Option<Value>> {
    let Some(path) = cdata(owner).autoload.get(&name.0).cloned() else { return Ok(const_get_own(owner, name)) };
    // another thread is running this autoload: wait for it (CRuby's autoload lock)
    if autoload_in_progress_elsewhere(owner, name) {
        crate::sched::sched_wait(th, &mut || !autoload_in_progress_elsewhere(owner, name), None)?;
        return Ok(const_get_own(owner, name));
    }
    if autoload_in_progress(owner, name) {
        return Ok(None);
    }
    if let Some(f) = resolve_feature(&path) {
        if wait_feature_lock(th, &f)? {
            return Ok(const_get_own(owner, name));
        }
        if feature_loading(&f) {
            return Ok(None);
        }
        if feature_loaded(&f) {
            cdata(owner).autoload.remove(&name.0);
            return Ok(const_get_own(owner, name));
        }
    }
    autoload_begin(owner, name, &path);
    // Ractor is part of the VM in Ruby. A user require override can
    // itself reference Ractor.main? before this lazy prelude has run.
    let r = if owner == vm().c.object && name == intern("Ractor") && path == "jdruby/ractor" {
        require(th, &path).map(Value::from_bool)
    } else {
        call(th, vm().main_obj, intern("require"), &[str_from(&path)])
    };
    autoload_end(owner, name);
    let loaded = r?;
    let v = const_get_own(owner, name);
    if v.is_none() {
        cdata(owner).autoload.remove(&name.0);
        if loaded.truthy() && gvar_raw("$VERBOSE").truthy() {
            let pre = crate::exc::backtrace_site(th).map(|s| format!("{s}: ")).unwrap_or_default();
            let msg = format!("{pre}warning: Expected {path} to define {}::{} but it didn't\n", class_name(owner), sym_str(name));
            call(th, vm().c.warning, intern("warn"), &[str_from(msg)])?;
        }
    }
    Ok(v)
}
/// `k::name` with ancestors (+Object for modules), autoload and const_missing.
pub fn const_get_in(th: &mut Thread, k: Value, name: Value, exclude_object: bool) -> R {
    resolve_const_in(th, k, name, exclude_object).map(|x| x.0)
}

fn resolve_const_in(th: &mut Thread, k: Value, name: Value, exclude_object: bool) -> R<(Value, bool)> {
    if !autoloads_active() {
        if let Some((owner, v)) = plain_constant(k, name, exclude_object) {
            return resolved_constant(th, owner, name, v);
        }
    }
    const_lookup_slow(th, k, name, exclude_object).map(|v| (v, false))
}

// A Ruby callback can change the ancestor chain. Keep a snapshot across
// requires and scheduler switches, never an iterator into a mutable class.
fn const_lookup_slow(th: &mut Thread, k: Value, name: Value, exclude_object: bool) -> R {
    // CRuby rb_const_search: each ancestor in order, its own constant first, then its
    // pending autoload (so Engine's `autoload :Configuration` beats an already loaded
    // Railtie::Configuration further up); scoped lookups (`K::X`) stop at Object.
    let obj = vm().c.object;
    let mut chain: Vec<Value> = crate::class::const_chain(k);
    if !exclude_object && (cdata(k).is_module || cdata(k).singleton) {
        chain.extend(ancestors(obj).iter().copied());
    }
    let own = |chain: &[Value]| -> Option<Value> {
        for &a in chain {
            if exclude_object && a == obj && k != obj {
                // CRuby rb_const_search_from: a constant found in Object itself is "not
                // found"; modules included after Object are still searched
                if const_get_own(obj, name).is_some() {
                    break;
                }
                continue;
            }
            if let Some(v) = const_get_own(a, name) {
                return Some(v);
            }
        }
        None
    };
    for &a in chain.iter() {
        if exclude_object && a == obj && k != obj {
            if const_get_own(obj, name).is_some() || cdata(obj).autoload.contains_key(&name.0) {
                break;
            }
            continue;
        }
        if let Some(v) = const_get_own(a, name) {
            if autoloads_active() && autoload_in_progress_elsewhere(a, name) {
                autoload_wait_visible(th, a, name)?;
                return const_get_in(th, k, name, exclude_object);
            }
            return resolved_constant(th, a, name, v).map(|x| x.0);
        }
        if cdata(a).autoload.contains_key(&name.0) && autoload_in_progress_elsewhere(a, name) {
            autoload_wait_visible(th, a, name)?;
            return const_get_in(th, k, name, exclude_object);
        }
        if cdata(a).autoload.contains_key(&name.0) && !autoload_in_progress(a, name) {
            if let Some(v) = autoload_load(th, a, name)? {
                return Ok(v);
            }
            // the autoloaded file may define the constant elsewhere in the chain
            // (declared in a parent, defined in the class itself)
            if let Some(v) = own(&chain) {
                return Ok(v);
            }
        }
    }
    call(th, k, sym::CONST_MISSING, &[name])
}
pub fn raise_uninit_const(th: &mut Thread, k: Value, name: Value) -> Exc {
    let msg = if k == vm().c.object || !is_class_or_module(k) {
        format!("uninitialized constant {}", sym_str(name))
    } else {
        format!("uninitialized constant {}::{}", class_name(k), sym_str(name))
    };
    raise_name_error(th, msg, name, k)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_const_get(th: *mut ThreadHead, fr: *mut Frame, name: Value, cache: *mut SlotCache) -> Value {
    let serial = vm().const_serial;
    if !cache.is_null() {
        let c = &*cache;
        if c.words[0] == serial && c.words[1] != 0 {
            return Value(c.words[1]);
        }
    }
    let scope = cref_of(fr);
    let dynamic = rcref(scope).dynamic;
    if dynamic && !crate::vm::ractor_seen() && !autoloads_active() {
        // A method compiled once can run under several singleton classes.
        // The lexical scope and the GC epoch are part of this cache key.
        if let Some(v) = gconst_hit(scope, name, GCONST_LEXICAL) {
            return v;
        }
    }
    let Ok((r, plain)) = resolve_lexical(t(th), fr, name) else { return Value::UNDEF };
    // compat11: with Ractors, every read is checked and nothing is cached
    if crate::vm::ractor_seen() {
        if !r.is_undef() && crate::vm::ractor_iso_check(t(th), 1, rcref(const_cref(fr)).klass, name, r).is_err() {
            return Value::UNDEF;
        }
        return r;
    }
    if plain && !r.is_undef() && vm().const_serial == serial && !autoloads_active() {
        if dynamic {
            if gconst_on() {
                gconst_store(scope, name, GCONST_LEXICAL, serial, r);
            }
        } else if !cache.is_null() {
            (*cache).words = [serial, r.0];
        }
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_const_get_from(th: *mut ThreadHead, base: Value, name: Value) -> Value {
    if crate::vm::ractor_seen() {
        let v = const_get_from_slow(th, base, name);
        if !v.is_undef() && crate::vm::ractor_iso_check(t(th), 1, base, name, v).is_err() {
            return Value::UNDEF;
        }
        return v;
    }
    if let Some(v) = gconst_hit(base, name, 1) {
        return v;
    }
    let s0 = vm().const_serial;
    let v = const_get_from_slow(th, base, name);
    gconst_fill(base, name, 1, s0, v);
    v
}
// yj3: global constant cache for the uncached `base::Name` / `::Name` reads of
// tier-2 code (jd_rt_const_get_from/_top: 1.2% of the Rails request path,
// every read walked const_private_owner + deprecation + the lookup chain).
// Entry (base, name|kind, const_serial, gc epoch, value). Filled only for a
// plain hit (the same rule as yj2's per-site ICs in interp ic_const.rs: found
// in a constant table on the lookup path, no autoload ahead, not private, not
// deprecated, no const_missing, serial unchanged by the lookup). Any GC bumps
// the epoch (a dead base can not match after its address is reused); constant
// set/remove/include/private_constant/deprecate_constant bump const_serial.
// Kill switch JDRUBY_GCONST_CACHE=0.
const GCONST_N: usize = 2048;
const GCONST_LEXICAL: u64 = 3;
struct GConst(std::cell::UnsafeCell<[[u64; 5]; GCONST_N]>);
unsafe impl Sync for GConst {}
static GCONST: GConst = GConst(std::cell::UnsafeCell::new([[0; 5]; GCONST_N]));
static GCONST_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
unsafe fn gconst_weak(_cx: &jdruby_gc::WeakCtx) {
    GCONST_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
fn gconst_on() -> bool {
    static E: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *E.get_or_init(|| {
        let on = std::env::var("JDRUBY_GCONST_CACHE").map_or(true, |v| v != "0");
        if on {
            jdruby_gc::add_weak_callback(gconst_weak);
        }
        on
    })
}
#[inline]
fn gconst_slot(base: Value, name: Value, kind: u64) -> usize {
    (((base.0 >> 3) ^ (name.0 >> 2) ^ (name.0 >> 13) ^ kind) as usize) & (GCONST_N - 1)
}
#[inline]
fn gconst_hit(base: Value, name: Value, kind: u64) -> Option<Value> {
    if !gconst_on() {
        return None;
    }
    // Ruby code runs on one OS thread at a time; the GC only bumps the epoch
    let e = unsafe { &(*GCONST.0.get())[gconst_slot(base, name, kind)] };
    let ep = GCONST_EPOCH.load(std::sync::atomic::Ordering::Relaxed);
    (e[0] == base.0 && e[1] == (name.0 ^ kind) && e[2] == vm().const_serial && e[3] == ep && e[4] != 0).then_some(Value(e[4]))
}
fn gconst_fill(base: Value, name: Value, kind: u64, s0: u64, v: Value) {
    if !gconst_on() || v.is_undef() || v.0 == 0 || vm().const_serial != s0 || !is_class_or_module(base) || autoloads_active() {
        return;
    }
    let Some((owner, hit)) = plain_constant(base, name, kind == 1) else { return };
    if hit != v || cdata(owner).private_consts.contains(&name.0) || cdata(owner).deprecated_const(name) {
        return;
    }
    gconst_store(base, name, kind, s0, v);
}
fn gconst_store(base: Value, name: Value, kind: u64, s0: u64, v: Value) {
    let ep = GCONST_EPOCH.load(std::sync::atomic::Ordering::Relaxed);
    let e = unsafe { &mut (*GCONST.0.get())[gconst_slot(base, name, kind)] };
    *e = [base.0, name.0 ^ kind, s0, ep, v.0];
}
/// Find the defining module and value without running Ruby or copying
/// ancestor lists. Yield to the slow path on any intervening autoload.
pub fn plain_constant(k: Value, name: Value, exclude_object: bool) -> Option<(Value, Value)> {
    let obj = vm().c.object;
    // The class owns its constant table even when methods are prepended.
    if let Some(v) = const_get_own(k, name) {
        return Some((k, v));
    }
    if cdata(k).autoload.contains_key(&name.0) {
        return None;
    }
    let include_object = !exclude_object && (cdata(k).is_module || cdata(k).singleton);
    let fallback = if include_object { ancestors(obj) } else { &[] };
    for &a in ancestors(k).iter().chain(fallback) {
        if a == k {
            continue;
        }
        if exclude_object && a == obj && k != obj {
            if const_get_own(obj, name).is_some() || cdata(obj).autoload.contains_key(&name.0) {
                return None;
            }
            continue;
        }
        if let Some(v) = const_get_own(a, name) {
            return Some((a, v));
        }
        if cdata(a).autoload.contains_key(&name.0) {
            return None;
        }
    }
    None
}
unsafe fn const_get_from_slow(th: *mut ThreadHead, base: Value, name: Value) -> Value {
    let th = t(th);
    if !is_class_or_module(base) {
        let s = inspect_str(th, base).unwrap_or_default();
        th.type_error(format!("{} is not a class/module", s));
        return Value::UNDEF;
    }
    if const_private_owner(base, name).is_some() {
        return unr(private_const_ref(th, base, name));
    }
    let had_autoload = cdata(base).autoload.contains_key(&name.0);
    let r = const_get_in(th, base, name, true);
    // the autoloaded file made the constant private (zeitwerk; compat4)
    if had_autoload && r.is_ok() && const_private_owner(base, name).is_some() {
        return unr(private_const_ref(th, base, name));
    }
    unr(r)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_const_get_top(th: *mut ThreadHead, name: Value) -> Value {
    let obj = vm().c.object;
    if crate::vm::ractor_seen() {
        let v = const_get_top_slow(th, name);
        if !v.is_undef() && crate::vm::ractor_iso_check(t(th), 1, obj, name, v).is_err() {
            return Value::UNDEF;
        }
        return v;
    }
    if let Some(v) = gconst_hit(obj, name, 2) {
        return v;
    }
    let s0 = vm().const_serial;
    let v = const_get_top_slow(th, name);
    gconst_fill(obj, name, 2, s0, v);
    v
}
unsafe fn const_get_top_slow(th: *mut ThreadHead, name: Value) -> Value {
    let th = t(th);
    if const_private_owner(vm().c.object, name).is_some() {
        return unr(private_const_ref(th, vm().c.object, name));
    }
    unr(const_get_in(th, vm().c.object, name, false))
}
pub fn deprecate_const(k: Value, name: Value) {
    cdata(k).const_metadata.get_or_insert_with(Default::default).deprecated.insert(name.0);
    vm().const_serial += 1;
}
/// rb_const_warn_if_deprecated: "constant K::N is deprecated" (category :deprecated).
pub fn const_warn_if_deprecated(th: &mut Thread, k: Value, name: Value) -> R<()> {
    if !cdata(k).deprecated_const(name) || gvar_raw("$VERBOSE").is_nil() {
        return Ok(());
    }
    let w = vm().c.warning;
    if !call(th, w, intern("[]"), &[intern("deprecated")])?.truthy() {
        return Ok(());
    }
    let pre = match backtrace(th, 0).first() {
        Some(l) => format!("{}: warning: ", l.split(":in ").next().unwrap_or(l)),
        None => "warning: ".to_string(),
    };
    let full = if k == vm().c.object { sym_str(name).to_string() } else { format!("{}::{}", class_name(k), sym_str(name)) };
    let m = str_from(format!("{}constant {} is deprecated\n", pre, full));
    call(th, w, intern("warn"), &[m])?;
    Ok(())
}
/// A scoped reference to a private constant: `const_missing` of the receiver (CRuby);
/// the default one raises "private constant X::Y referenced".
pub fn private_const_ref(th: &mut Thread, k: Value, name: Value) -> R {
    let user_cm = find_method(class_of(k), sym::CONST_MISSING).is_some_and(|m| rme(m).owner != vm().c.module);
    if user_cm {
        return call(th, k, sym::CONST_MISSING, &[name]);
    }
    let k = const_private_owner(k, name).unwrap_or(k);
    let msg = if k == vm().c.object { format!("private constant Object::{} referenced", sym_str(name)) } else { format!("private constant {}::{} referenced", class_name(k), sym_str(name)) };
    Err(raise_name_error(th, msg, name, k))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_const_set(th: *mut ThreadHead, fr: *mut Frame, base: Value, name: Value, val: Value) -> Value {
    let th = t(th);
    let k = if base.is_undef() { rcref(const_cref(fr)).klass } else { base };
    if !is_class_or_module(k) {
        let s = inspect_str(th, k).unwrap_or_default();
        th.type_error(format!("{} is not a class/module", s));
        return Value::UNDEF;
    }
    if is_frozen(k) {
        raise_frozen(th, k);
        return Value::UNDEF;
    }
    if const_redefine_warn(th, k, name).is_err() {
        return Value::UNDEF;
    }
    if crate::vm::ractor_seen() && crate::vm::ractor_iso_check(th, 2, k, name, val).is_err() {
        return Value::UNDEF;
    }
    const_set(k, name, val);
    if const_added_hook(th, k, name).is_err() {
        return Value::UNDEF;
    }
    val
}

fn replace_const_site(k: Value, name: Value, site: Option<String>) -> Option<String> {
    let md = &mut cdata(k).const_metadata;
    match site {
        Some(s) => md.get_or_insert_with(Default::default).sites.insert(name.0, s),
        None => md.as_mut()?.sites.remove(&name.0),
    }
}

/// Records the current site as the definition site of `k::name` (class/module keywords).
pub fn const_site_record(th: &Thread, k: Value, name: Value) {
    replace_const_site(k, name, crate::exc::backtrace_site(th));
}
/// Module#const_source_location: ("file", line) of the last assignment of `k::name`.
pub fn const_site(k: Value, name: Value) -> Option<(String, u32)> {
    let s = cdata(k).const_metadata.as_ref()?.sites.get(&name.0)?;
    let (f, l) = s.rsplit_once(':')?;
    Some((f.to_string(), l.parse().ok()?))
}
/// Record the new definition and report any previous assignment through Warning.warn.
pub fn const_redefine_warn(th: &mut Thread, k: Value, name: Value) -> R<()> {
    let site = crate::exc::backtrace_site(th);
    let prev = replace_const_site(k, name, site.clone());
    if const_get_own(k, name).is_none() || gvar_raw("$VERBOSE").is_nil() {
        return Ok(());
    }
    let n = sym_str(name);
    let full = if k == vm().c.object { n.to_string() } else { format!("{}::{}", class_name(k), n) };
    let pre = site.map(|s| format!("{}: ", s)).unwrap_or_default();
    let w = vm().c.warning;
    call(th, w, intern("warn"), &[str_from(format!("{}warning: already initialized constant {}\n", pre, full))])?;
    if let Some(p) = prev {
        call(th, w, intern("warn"), &[str_from(format!("{}: warning: previous definition of {} was here\n", p, n))])?;
    }
    Ok(())
}

/// Frame that owns `$~`/`$_` for `fr` (blocks share their method's).
pub fn special_frame(th: &Thread, fr: *mut Frame) -> *mut Frame {
    let mut f = fr;
    while !f.is_null() && unsafe { (*f).meta.is_null() } {
        f = unsafe { (*f).prev };
    }
    if f.is_null() {
        return f;
    }
    // yj8: also binding-eval frames (binding.rs svar_home_of)
    let home = crate::binding::svar_home_of(f);
    if home != f {
        let mut g = th.head.frame;
        let mut creator = std::ptr::null_mut::<Frame>();
        while !g.is_null() {
            if g == home {
                return home;
            }
            // A block can run after its original method returned. A nested
            // lambda/block still shares $~ with the active enclosing block.
            if g != f && is_block_frame(unsafe { &*f }) {
                let p = rproc(unsafe { (*f).data });
                if g == p.creator && unsafe { (*g).data } == p.creator_data {
                    creator = g;
                }
            }
            g = unsafe { (*g).prev };
        }
        if !creator.is_null() {
            return creator;
        }
    }
    f
}
fn specials_get(th: &Thread, fr: *mut Frame, idx: usize) -> Value {
    let f = special_frame(th, fr);
    if f.is_null() {
        return Value::NIL;
    }
    let s = unsafe { (*f).specials };
    if is_array(s) {
        ary(s).get(idx).copied().unwrap_or(Value::NIL)
    } else if idx == 0 && s.is_heap() {
        // al3: `$~` alone, stored directly (specials_set)
        s
    } else {
        Value::NIL
    }
}
/// al3: `Frame::specials` holds nil, the `$~` MatchData itself, or (once `$_`
/// is set, or with JDRUBY_SPECIALS_DIRECT=0) the [$~, $_] Array: a frame that
/// only matches allocates no Array (Rails: ~380 per request; CRuby's svar
/// slot). The slot is a conservatively scanned root: no barrier.
fn specials_direct() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("JDRUBY_SPECIALS_DIRECT").as_deref() != Ok("0"))
}
fn specials_set(th: &Thread, fr: *mut Frame, idx: usize, v: Value) {
    let f = special_frame(th, fr);
    if f.is_null() {
        return;
    }
    unsafe {
        let s = (*f).specials;
        if !is_array(s) && idx == 0 && specials_direct() && (v.is_nil() || v.is_heap() && kind_of_heap(v) == Kind::MatchData as u8) {
            (*f).specials = v;
            return;
        }
        if !is_array(s) {
            // (a directly stored `$~` moves into the Array)
            if s.is_heap() {
                let a = ary_new(vec![s, Value::NIL]);
                (*f).specials = a;
                ary(a)[idx] = v;
                wb(a, v);
                return;
            }
            (*f).specials = ary_new(vec![Value::NIL, Value::NIL]);
        }
        ary((*f).specials)[idx] = v;
        wb((*f).specials, v);
    }
}
/// `$~` of the innermost Ruby frame (builtins like `=~` call this).
pub fn last_match(th: &Thread) -> Value {
    specials_get(th, th.head.frame, 0)
}
pub fn set_last_match(th: &Thread, v: Value) {
    specials_set(th, th.head.frame, 0, v)
}
pub fn last_line(th: &Thread) -> Value {
    specials_get(th, th.head.frame, 1)
}
pub fn set_last_line(th: &Thread, v: Value) {
    specials_set(th, th.head.frame, 1, v)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_special_get(th: *mut ThreadHead, fr: *mut Frame, kind: u64, n: u64) -> Value {
    let th = t(th);
    if kind == 6 {
        return specials_get(th, fr, 1);
    }
    let m = specials_get(th, fr, 0);
    if kind == 0 || m.is_nil() {
        return m;
    }
    let r = match kind {
        1 => call(th, m, sym::AREF, &[Value::fixnum(n as i64)]),
        2 => call(th, m, sym::AREF, &[Value::fixnum(0)]),
        3 => call_str(th, m, "pre_match", &[]),
        4 => call_str(th, m, "post_match", &[]),
        _ => call_str(th, m, "captures", &[]).map(|c| if is_array(c) { ary(c).iter().rev().find(|x| x.truthy()).copied().unwrap_or(Value::NIL) } else { Value::NIL }),
    };
    unr(r)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_special_set(th: *mut ThreadHead, fr: *mut Frame, kind: u64, val: Value) -> Value {
    // `$~ = x`: nil or a MatchData (CRuby match_setter)
    if kind != 6 && !val.is_nil() && !is_a(val, vm().c.match_data) {
        let th = t(th);
        th.type_error(format!("wrong argument type {} (expected MatchData)", class_name(obj_class(val))));
        return Value::UNDEF;
    }
    specials_set(t(th), fr, if kind == 6 { 1 } else { 0 }, val);
    val
}

// ---- definitions -------------------------------------------------------------------
fn me_arity_from_meta(meta: *const FuncMeta) -> i32 {
    if meta.is_null() {
        return -1;
    }
    if meta as usize & 1 != 0 {
        // cg32: a compact lazy-def stub reference (obj.rs RMe::meta)
        return crate::obj::ME_STUB_ARITY.get().map_or(-1, |h| h(meta));
    }
    let ps = unsafe { &(*meta).params };
    let req = (ps.req + ps.post) as i32 + (ps.kw_required > 0) as i32;
    if ps.rest_slot >= 0 || ps.opt > 0 || (ps.kw_count > ps.kw_required && ps.kw_required == 0 && false) {
        -(req + 1)
    } else {
        req
    }
}
fn always_private(name: Value) -> bool {
    matches!(sym_str(name), "initialize" | "initialize_copy" | "initialize_clone" | "initialize_dup" | "respond_to_missing?")
}
pub static WARN_REDEFINED: std::sync::OnceLock<fn(&mut Thread, Value, Value) -> R<()>> = std::sync::OnceLock::new();
pub fn method_added_hook(th: &mut Thread, cls: Value, name: Value) -> R<()> {
    if let Some(hook) = WARN_REDEFINED.get() {
        if crate::assume::op_bit(cls, name) & vm().redef != 0 {
            hook(th, cls, name)?;
        }
    }
    let d = cdata(cls);
    if d.singleton {
        let a = d.attached;
        match find_method(class_of(a), sym::SINGLETON_METHOD_ADDED) {
            Some(m) => {
                // Numeric#singleton_method_added is a builtin that raises (num_sadded)
                if rme(m).kind != MeKind::Builtin || rme(m).owner == vm().c.numeric {
                    call(th, a, sym::SINGLETON_METHOD_ADDED, &[name])?;
                }
            }
            // undefined (undef_method): the call goes to method_missing -> NoMethodError
            None => {
                call(th, a, sym::SINGLETON_METHOD_ADDED, &[name])?;
            }
        }
    } else if let Some(m) = find_method(class_of(cls), sym::METHOD_ADDED) {
        if rme(m).kind != MeKind::Builtin {
            call(th, cls, sym::METHOD_ADDED, &[name])?;
        }
    }
    Ok(())
}
/// Defines a compiled method `name` in `cls`.
pub fn define_compiled(th: &mut Thread, cls: Value, name: Value, code: JdFn, meta: *const FuncMeta, visi: Visi, cref: Value, module_func: bool) -> R {
    let visi = if always_private(name) { Visi::Private } else { visi };
    let me = me_new(cls, name, MeKind::Compiled, visi);
    let m = rme(me);
    m.func = code;
    m.meta_raw = meta;
    m.cref = cref;
    m.arity = me_arity_from_meta(meta);
    add_method(cls, name, me);
    if module_func {
        let sc = singleton_class(th, cls)?;
        let m2 = me_dup(me);
        rme(m2).owner = sc;
        rme(m2).visi = Visi::Public;
        add_method(sc, name, m2);
    }
    method_added_hook(th, cls, name)?;
    Ok(name)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_def_method(th: *mut ThreadHead, fr: *mut Frame, name: Value, code: JdFn, meta: *const FuncMeta) -> Value {
    let th = t(th);
    let cref = cref_of(fr);
    let c = rcref(cref);
    // `def` inside a method body defines on the class of the method's cref
    let in_method = !fr.is_null() && is_internal((*fr).data, INT_ME);
    let (visi, mf) = if in_method { (Visi::Public, false) } else { (c.visi, c.module_func) };
    let cls = c.klass;
    // compat12: instance_eval/instance_exec on an object without a singleton class
    // (Integer, Float, Symbol): `def` raises (CRuby cref of such an eval has no class)
    if !in_method && c.eval_block && !fr.is_null() && { let o = (*fr).self_; singleton_class_of(o).is_none() || is_bignum(o) || is_float(o) } {
        th.raise(vm().c.type_error, "can't define singleton");
        return Value::UNDEF;
    }
    if is_frozen(cls) {
        raise_frozen(th, cls);
        return Value::UNDEF;
    }
    // a singleton class of a frozen object is frozen too (rb_frozen_class_p)
    if cdata(cls).singleton && cdata(cls).attached.is_heap() && is_frozen(cdata(cls).attached) {
        raise_frozen(th, cdata(cls).attached);
        return Value::UNDEF;
    }
    unr(define_compiled(th, cls, name, code, meta, visi, cref, mf))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_def_smethod(th: *mut ThreadHead, fr: *mut Frame, recv: Value, name: Value, code: JdFn, meta: *const FuncMeta) -> Value {
    let th = t(th);
    if is_bignum(recv) || is_float(recv) {
        th.type_error("can't define singleton");
        return Value::UNDEF;
    }
    if recv.is_heap() && is_frozen(recv) {
        raise_frozen(th, recv);
        return Value::UNDEF;
    }
    let sc = match singleton_class(th, recv) {
        Ok(c) => c,
        Err(_) => return Value::UNDEF,
    };
    if is_frozen(sc) {
        raise_frozen(th, recv);
        return Value::UNDEF;
    }
    unr(define_compiled(th, sc, name, code, meta, Visi::Public, cref_of(fr), false))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_def_class(th: *mut ThreadHead, fr: *mut Frame, base: Value, name: Value, superclass: Value) -> Value {
    unr(def_class(t(th), fr, base, name, superclass))
}
pub fn def_class(th: &mut Thread, fr: *mut Frame, base: Value, name: Value, sup: Value) -> R {
    let container = if base.is_undef() { rcref(const_cref(fr)).klass } else { base };
    if !is_class_or_module(container) {
        let s = inspect_str(th, container)?;
        return Err(th.type_error(format!("{} is not a class/module", s)));
    }
    if !sup.is_undef() && !is_class(sup) {
        return Err(th.type_error(format!("superclass must be an instance of Class (given an instance of {})", class_name(obj_class(sup)))));
    }
    // `class A::X` with X private in A (CRuby: a scoped reference)
    if !base.is_undef() && const_get_own(container, name).is_some() && cdata(container).private_consts.contains(&name.0) {
        return Err(private_const_ref(th, container, name).err().unwrap_or_else(|| raise_uninit_const(th, container, name)));
    }
    // `class X` while an autoload for X is registered in the container: load it first
    // (CRuby vm_check_if_class -> rb_autoload_load); undefined afterwards -> define.
    let existing = match const_get_own(container, name) {
        Some(v) => Some(v),
        None if cdata(container).autoload.contains_key(&name.0) => autoload_load(th, container, name)?,
        None => None,
    };
    if let Some(c) = existing {
        if !is_class(c) {
            let prev = const_site(container, name).map(|(f, l)| format!("\n{}:{}: previous definition of {} was here", f, l, sym_str(name))).unwrap_or_default();
            return Err(th.type_error(format!("{} is not a class{}", sym_str(name), prev)));
        }
        if !sup.is_undef() && superclass_of(c) != sup {
            return Err(th.type_error(format!("superclass mismatch for class {}", sym_str(name))));
        }
        return Ok(c);
    }
    let s = if sup.is_undef() { vm().c.object } else { sup };
    if cdata(s).singleton {
        return Err(th.type_error("can't make subclass of singleton class"));
    }
    if s == vm().c.class {
        return Err(th.type_error("can't make subclass of Class"));
    }
    let c = class_new(s);
    const_set(container, name, c);
    const_site_record(th, container, name);
    const_added_hook(th, container, name)?;
    call(th, s, sym::INHERITED, &[c])?;
    Ok(c)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_def_module(th: *mut ThreadHead, fr: *mut Frame, base: Value, name: Value) -> Value {
    let th = t(th);
    let container = if base.is_undef() { rcref(const_cref(fr)).klass } else { base };
    if !base.is_undef() && is_class_or_module(container) && const_get_own(container, name).is_some() && cdata(container).private_consts.contains(&name.0) {
        if let Err(e) = private_const_ref(th, container, name) {
            let _ = e;
            return Value::UNDEF;
        }
    }
    let existing = match const_get_own(container, name) {
        Some(v) => Some(v),
        None if cdata(container).autoload.contains_key(&name.0) => match autoload_load(th, container, name) {
            Ok(v) => v,
            Err(_) => return Value::UNDEF,
        },
        None => None,
    };
    if let Some(m) = existing {
        if !is_module(m) {
            let prev = const_site(container, name).map(|(f, l)| format!("\n{}:{}: previous definition of {} was here", f, l, sym_str(name))).unwrap_or_default();
            th.type_error(format!("{} is not a module{}", sym_str(name), prev));
            return Value::UNDEF;
        }
        return m;
    }
    let m = module_new();
    const_set(container, name, m);
    const_site_record(th, container, name);
    if const_added_hook(th, container, name).is_err() {
        return Value::UNDEF;
    }
    m
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_singleton_class(th: *mut ThreadHead, obj: Value) -> Value {
    unr(exposed_singleton_class(t(th), obj))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_exec_body(th: *mut ThreadHead, fr: *mut Frame, module: Value, code: JdFn, _meta: *const FuncMeta) -> Value {
    let parent = cref_of(fr);
    let cref = cref_new(module, parent);
    // The same body and method code can be reused for many singleton
    // classes, each with its own lexical constant tables.
    rcref(cref).dynamic = cdata(module).singleton || parent.truthy() && rcref(parent).dynamic;
    code(th, module, 0, std::ptr::null(), Value::NIL, cref)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_alias(th: *mut ThreadHead, fr: *mut Frame, new: Value, old: Value) -> Value {
    let th = t(th);
    let c = rcref(cref_of(fr));
    // compat12: as for def, an instance_eval on Integer/Symbol/Float has no class
    if c.eval_block && !fr.is_null() && !is_internal((*fr).data, INT_ME) && { let o = (*fr).self_; singleton_class_of(o).is_none() || is_bignum(o) || is_float(o) } {
        th.raise(vm().c.type_error, "can't define singleton");
        return Value::UNDEF;
    }
    let k = c.klass;
    match alias_method(th, k, new, old) {
        Ok(()) => Value::NIL,
        Err(_) => Value::UNDEF,
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_gvar_alias(_th: *mut ThreadHead, new: Value, old: Value) -> Value {
    gvar_alias(new, old);
    Value::NIL
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_undef(th: *mut ThreadHead, fr: *mut Frame, name: Value) -> Value {
    let th = t(th);
    let k = rcref(cref_of(fr)).klass;
    if find_method(k, name).is_none() {
        raise_name_error(th, format!("undefined method '{}' for class '{}'", sym_str(name), class_name(k)), name, k);
        return Value::UNDEF;
    }
    undef_method(k, name);
    Value::NIL
}

// ---- literals ---------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn jd_rt_str_new(_th: *mut ThreadHead, ptr: *const u8, len: usize, flags: u64) -> Value {
    let enc = if flags & 1 != 0 { ENC_BINARY } else if flags & 4 != 0 { ENC_ASCII } else { ENC_UTF8 };
    if flags & 2 != 0 {
        return fstring(sl8(ptr, len), enc);
    }
    let v = str_new_class(sl8(ptr, len), enc, vm().c.string);
    // Ruby 3.4+ chilled literal: not frozen, the first mutation warns (deprecated)
    if flags & 8 == 0 && !NO_CHILL.load(std::sync::atomic::Ordering::Relaxed) {
        jdruby_gc::fl_set(v, FL_CHILLED);
    }
    v
}
/// `--disable-frozen-string-literal` (set by the driver): String literals are
/// plain mutable Strings, not chilled.
pub static NO_CHILL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Header bits of chilled Strings (literal / Symbol#to_s result), see core string.rs.
pub const FL_CHILLED: u64 = 1 << 21;
pub const FL_CHILLED_SYM: u64 = 1 << 22;
static mut FSTRINGS: Option<crate::fx::FxHashMap<(Vec<u8>, u64), Value>> = None;
/// The table's values in insertion order: entries are never removed, so a
/// young collection visits only the ones after the old prefix (rt20: the
/// 11.6k Rails fstrings cost 0.3-0.5 ms in every young pause).
static mut FSTRING_ROOTS: jdruby_gc::GenRoots = jdruby_gc::GenRoots::new();
unsafe fn fstring_roots(v: &mut jdruby_gc::Visitor) {
    (*(&raw mut FSTRING_ROOTS)).visit(v);
}
/// al3: String#-@ of a plain String through the same table as frozen
/// literals (CRuby: one fstring table): the existing entry for its bytes and
/// encoding, else `s` itself when frozen (a frozen copy otherwise), entered.
/// `None`: the table is full (`cap` entries): the caller keeps its fallback.
pub fn fstring_intern(s: Value, cap: usize) -> Option<Value> {
    let m = unsafe { &mut *(&raw mut FSTRINGS) };
    if m.is_none() {
        jdruby_gc::add_root_provider(fstring_roots);
        *m = Some(Default::default());
    }
    let m = m.as_mut().unwrap();
    let enc = str_enc(s);
    if let Some(&v) = m.get(&(rstr(s).s.to_vec(), enc)) {
        return Some(v);
    }
    if m.len() >= cap {
        return None;
    }
    let chilled = hdr(s).flags & (FL_CHILLED | FL_CHILLED_SYM) != 0;
    let f = if is_frozen(s) && !chilled { s } else { freeze(str_new_class(&rstr(s).s, enc, vm().c.string)) };
    jdruby_gc::pin_permanent(f);
    m.insert((rstr(f).s.to_vec(), enc), f);
    unsafe { (*(&raw mut FSTRING_ROOTS)).push(f) };
    Some(f)
}
/// compat11: is `s` the fstring-table entry for its content (a deduplicated String)?
pub fn is_fstring(s: Value) -> bool {
    let m = unsafe { &*(&raw const FSTRINGS) };
    match m.as_ref() {
        Some(m) => m.get(&(rstr(s).s.to_vec(), str_enc(s))) == Some(&s),
        None => false,
    }
}
/// Interned frozen String for a `frozen_string_literal` literal: the same
/// object for equal content and encoding (CRuby fstring table).
pub fn fstring(b: &[u8], enc: u64) -> Value {
    let m = unsafe { &mut *(&raw mut FSTRINGS) };
    if m.is_none() {
        jdruby_gc::add_root_provider(fstring_roots);
        *m = Some(Default::default());
    }
    let m = m.as_mut().unwrap();
    if let Some(&v) = m.get(&(b.to_vec(), enc)) {
        return v;
    }
    let s = freeze(str_new_class(b, enc, vm().c.string));
    // compiled literal sites cache this address outside the heap (cg22):
    // never moved by evacuation; the table root keeps it alive
    jdruby_gc::pin_permanent(s);
    m.insert((b.to_vec(), enc), s);
    unsafe { (*(&raw mut FSTRING_ROOTS)).push(s) };
    s
}
/// Installed by jdruby-core (string.rs interp_concat): interpolation with encoding
/// negotiation and Encoding::CompatibilityError.
pub static STR_CONCAT_IMPL: std::sync::OnceLock<fn(&mut Thread, &[Value]) -> R> = std::sync::OnceLock::new();
pub static STR_TO_SYM_IMPL: std::sync::OnceLock<fn(&mut Thread, Value) -> R> = std::sync::OnceLock::new();
pub fn str_concat_parts(th: &mut Thread, parts: &[Value]) -> R {
    if let Some(f) = STR_CONCAT_IMPL.get() {
        return f(th, parts);
    }
    let mut out = Vec::new();
    for &p in parts {
        let s = to_s(th, p)?;
        out.extend_from_slice(&rstr(s).s);
    }
    Ok(str_from_vec(out, ENC_UTF8))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_str_concat(th: *mut ThreadHead, argc: usize, argv: *const Value) -> Value {
    unr(str_concat_parts(t(th), sl(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_str_to_sym(th: *mut ThreadHead, s: Value) -> Value {
    // Symbol interpolation uses the same validation and encoding rules as
    // String#to_sym, independent of any Ruby override.
    match STR_TO_SYM_IMPL.get() {
        Some(f) => unr(f(t(th), s)),
        None => intern_bytes(&rstr(s).s),
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_float_new(_th: *mut ThreadHead, f: f64) -> Value {
    float_new(f)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_int_from_str(th: *mut ThreadHead, ptr: *const u8, len: usize, radix: u64) -> Value {
    let s = String::from_utf8_lossy(sl8(ptr, len)).into_owned();
    match parse_int(&s, radix as u32) {
        Some(n) => int_from_big(n),
        None => {
            t(th).arg_error(format!("invalid integer literal: {}", s));
            Value::UNDEF
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_array_new(_th: *mut ThreadHead, argc: usize, argv: *const Value) -> Value {
    ary_from_slice(sl(argv, argc))
}
pub fn splat(th: &mut Thread, v: Value) -> R {
    if is_array(v) {
        // al1: copy-on-write view of the splatted Array (no element copy)
        return Ok(ary_sub_shared(v, 0, ary(v).len(), vm().c.array));
    }
    if v.is_nil() {
        return Ok(ary_new(vec![]));
    }
    match check_funcall(th, v, sym::TO_A, &[])? {
        Some(a) if is_array(a) => Ok(ary_new(ary(a).clone())),
        Some(a) if a.is_nil() => Ok(ary_new(vec![v])),
        Some(x) => {
            let c = class_name(obj_class(v));
            Err(th.type_error(format!("can't convert {} to Array ({}#to_a gives {})", c, c, class_name(obj_class(x)))))
        }
        None => Ok(ary_new(vec![v])),
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_splat(th: *mut ThreadHead, v: Value) -> Value {
    unr(splat(t(th), v))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_array_push(_th: *mut ThreadHead, a: Value, v: Value) -> Value {
    ary_push(a, v);
    a
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_array_concat(th: *mut ThreadHead, a: Value, o: Value) -> Value {
    let o = if is_array(o) { o } else { match splat(t(th), o) { Ok(x) => x, Err(_) => return Value::UNDEF } };
    let items = ary(o).clone();
    for x in items {
        ary_push(a, x);
    }
    a
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_hash_new(th: *mut ThreadHead, argc: usize, argv: *const Value) -> Value {
    let th = t(th);
    let a = sl(argv, argc);
    let h = hash_with_capacity(argc / 2);
    for kv in a.chunks(2) {
        if kv.len() == 2 && hash_set(th, h, kv[0], kv[1]).is_err() {
            return Value::UNDEF;
        }
    }
    h
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_hash_merge(th: *mut ThreadHead, h: Value, o: Value) -> Value {
    let th = t(th);
    if o.is_nil() {
        return h;
    }
    let o = match check_hash(th, o) {
        Ok(Some(x)) => x,
        Ok(None) => {
            raise_conv(th, o, "Hash");
            return Value::UNDEF;
        }
        Err(_) => return Value::UNDEF,
    };
    for (k, v) in hash_pairs(o) {
        if hash_set(th, h, k, v).is_err() {
            return Value::UNDEF;
        }
    }
    h
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_range_new(th: *mut ThreadHead, lo: Value, hi: Value, excl: u64) -> Value {
    let th = t(th);
    if !(lo.is_nil() || hi.is_nil() || lo.is_fixnum() && hi.is_fixnum()) {
        match call(th, lo, sym::CMP, &[hi]) {
            Ok(r) if r.is_nil() => {
                th.arg_error("bad value for range");
                return Value::UNDEF;
            }
            Ok(_) => {}
            Err(_) => return Value::UNDEF,
        }
    }
    range_new(lo, hi, excl != 0)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_regexp_new(th: *mut ThreadHead, src: Value, opts: u64) -> Value {
    let th = t(th);
    let _roots = root_scope();
    let args = [root(src), Value::fixnum(opts as i64)];
    match vm().hooks.regexp_literal {
        Some(compile) => unr(compile(th, &args)),
        None => unr(call(th, vm().c.regexp, sym::NEW, &args)),
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_block_proc(_th: *mut ThreadHead, fr: *mut Frame) -> Value {
    block_escape(frame_block(fr))
}
/// yj4 stack procs, ABI for compiled code (tier 2): with
/// `jd_rt_stack_proc_on() != 0`, a block literal passed to a call may be
/// built in an alloca of `size_of::<RProc>()` bytes (8-aligned) by
/// `jd_rt_stack_proc_make` instead of `jd_rt_make_proc`, passed as `blk`, and
/// must be closed by `jd_rt_stack_proc_exit` after the call returns (also on
/// the exception path). A direct (inline-cached) call must pass
/// `jd_rt_block_escape(blk)` unless `jd_rt_blk_ok(me) != 0`.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_stack_proc_on() -> u64 {
    stack_proc_on() as u64
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_stack_proc_make(_th: *mut ThreadHead, fr: *mut Frame, code: JdFn, meta: *const FuncMeta, env: Value, slot: *mut RProc) -> Value {
    const _: () = assert!(std::mem::size_of::<RProc>() <= jdruby_abi::rtfns::STACK_PROC_SLOT);
    // compiled code may emit stack procs (emit-time switch) while the
    // runtime switch was never queried: initialise CHECK/whitelist state
    let _ = stack_proc_on();
    stack_proc_make(slot, fr, code, meta, env)
}
/// (me, blk): `blk` if `me` may receive it as a frame block, else its heap
/// copy (compiled code calls it when the entry's `blk_ok` byte is clear).
#[no_mangle]
pub unsafe extern "C" fn jd_rt_blk_pass(me: Value, blk: Value) -> Value {
    if !is_stack_proc(blk) {
        return blk;
    }
    // (not cached in the byte for compiled entries: a lazy stub's meta is
    // replaced by the real one, and `&blk` methods depend on Proc#call)
    if blk_ok(me) {
        return blk;
    }
    note_escape(me);
    block_escape(blk)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_stack_proc_exit(blk: Value) {
    stack_proc_exit(blk)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_block_escape(blk: Value) -> Value {
    block_escape(blk)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_blk_ok(me: Value) -> u64 {
    blk_ok(me) as u64
}

// ---- exceptions ----------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn jd_rt_raise(th: *mut ThreadHead, exc: Value) -> Value {
    raise_value(t(th), exc);
    Value::UNDEF
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_exc_take(th: *mut ThreadHead) -> Value {
    let th = t(th);
    let p = th.head.pending;
    if is_internal(p, INT_THROW) || p.is_nil() {
        return Value::UNDEF;
    }
    th.head.pending = Value::NIL;
    th.errinfo = p;
    if trace_on(trace_ev::RESCUE) {
        let fr = th.head.frame;
        if trace_fire(th, trace_ev::RESCUE, fr, p).is_err() {
            return Value::UNDEF;
        }
    }
    p
}
pub fn exc_match(th: &mut Thread, exc: Value, m: Value) -> R<bool> {
    if is_array(m) {
        for x in ary(m).clone() {
            if exc_match(th, exc, x)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    if !is_class_or_module(m) {
        return Err(th.type_error("class or module required for rescue clause"));
    }
    if let Some(me) = find_method(class_of(m), sym::EQQ) {
        if rme(me).kind == MeKind::Builtin && rme(me).owner == vm().c.module {
            return Ok(is_a(exc, m));
        }
    }
    Ok(call(th, m, sym::EQQ, &[exc])?.truthy())
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_exc_match(th: *mut ThreadHead, exc: Value, m: Value) -> Value {
    match exc_match(t(th), exc, m) {
        Ok(b) => Value::from_bool(b),
        Err(_) => Value::UNDEF,
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_errinfo_set(th: *mut ThreadHead, e: Value) -> Value {
    t(th).errinfo = e;
    Value::NIL
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_throw(th: *mut ThreadHead, fr: *mut Frame, kind: u64, val: Value) -> Value {
    do_throw(t(th), fr, kind, val);
    Value::UNDEF
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_catch(th: *mut ThreadHead, fr: *mut Frame, kind: u64) -> Value {
    do_catch(t(th), fr, kind).unwrap_or(Value::UNDEF)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_pending_save(th: *mut ThreadHead) -> Value {
    let th = t(th);
    let p = std::mem::replace(&mut th.head.pending, Value::NIL);
    // an ensure body running during exception propagation sees it as $!
    if !p.is_nil() && !p.is_undef() && is_exception(p) {
        th.errinfo = p;
    }
    p
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_pending_restore(th: *mut ThreadHead, saved: Value) -> Value {
    let th = t(th);
    if saved.is_nil() || saved.is_undef() {
        return Value::NIL;
    }
    th.head.pending = saved;
    Value::UNDEF
}

// ---- defined? -------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn jd_rt_defined(th: *mut ThreadHead, fr: *mut Frame, kind: u64, a: Value, b: Value) -> Value {
    let th = t(th);
    let self_ = if fr.is_null() { vm().main_obj } else { (*fr).self_ };
    let r: Option<&str> = match kind {
        DEFINED_IVAR => ivar_defined(self_, a).then_some("instance-variable"),
        DEFINED_GVAR => gvar_defined(a).then_some("global-variable"),
        DEFINED_CVAR => cvar_lookup(cvar_base(fr), a).is_some().then_some("class variable"),
        DEFINED_CONST => {
            let cref = const_cref(fr);
            let mut c = cref;
            let mut found = false;
            // The outermost Object cref is not a lexical scope. The
            // ancestry fallback below decides whether Object is visible.
            while c.truthy() && rcref(c).parent.truthy() {
                let k = rcref(c).klass;
                let pending = autoload_pending(k, a);
                let receiver = rcref(c).eval_receiver && (const_get_own(real_class(k), a).is_some() || autoload_pending(real_class(k), a));
                if !rcref(c).eval_block && (const_get_own(k, a).is_some() || pending || receiver) {
                    found = true;
                    break;
                }
                c = rcref(c).parent;
            }
            (found || const_defined_anywhere(rcref(cref).klass, a)).then_some("constant")
        }
        DEFINED_CONST_FROM => {
            let a = if a.is_undef() || a.is_nil() { vm().c.object } else { a };
            (is_class_or_module(a) && const_defined_scoped(a, b)).then_some("constant")
        }
        DEFINED_METHOD => {
            let ok = match find_method(class_of(a), b) {
                Some(m) => rme(m).visi == Visi::Public || rme(m).visi == Visi::Protected && is_a(self_, real_class(rme(m).owner)),
                None => match check_funcall(th, a, sym::RESPOND_TO_MISSING, &[b, Value::FALSE]) {
                    Ok(Some(v)) => v.truthy(),
                    _ => {
                        th.clear_pending();
                        false
                    }
                },
            };
            ok.then_some("method")
        }
        // codegen passes (self, name); receiver-less calls see private methods
        DEFINED_FUNC => find_method(class_of(self_), if b.is_nil() || b.is_undef() { a } else { b }).is_some().then_some("method"),
        DEFINED_YIELD => frame_block(fr).truthy().then_some("yield"),
        DEFINED_ZSUPER => {
            let me = frame_me(fr);
            (is_internal(me, INT_ME) && find_super_method(class_of(self_), me).is_some()).then_some("super")
        }
        _ => None,
    };
    match r {
        // yj8: one interned frozen String per result (CRuby: the same
        // frozen object every time; was a new String per `defined?`)
        Some(s) => fstring(s.as_bytes(), ENC_UTF8),
        None => Value::NIL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_redef_flags(_th: *mut ThreadHead) -> *const u32 {
    &vm().redef
}

// ---- operator slow paths ------------------------------------------------------------------
#[inline]
fn op_call(th: &mut Thread, a: Value, name: Value, args: &[Value]) -> Value {
    unr(dispatch(th, a, name, args, Value::NIL, 0, std::ptr::null_mut()))
}
fn arith(th: *mut ThreadHead, a: Value, b: Value, op: IntOp, name: Value) -> Value {
    let th = t(th);
    let red = vm().redef;
    // a zero Integer divisor goes to the method so the backtrace has the
    // 'Integer#/' frame as in CRuby (compat5)
    let div0 = matches!(op, IntOp::Div | IntOp::Mod) && int_is_zero(b);
    if red & REDEF_INT_ARITH == 0 && is_integer(a) && is_integer(b) && !div0 {
        return unr(int_binop(th, op, a, b));
    }
    // a zero divisor of % goes to the method (ZeroDivisionError, CRuby 4.0 flo_mod)
    let mod0 = op == IntOp::Mod && num_to_f64(b) == Some(0.0);
    if red & REDEF_FLOAT_ARITH == 0 && is_float(a) && (is_float(b) || is_integer(b)) && !mod0 {
        return float_new(float_binop(op, float_val(a), num_to_f64(b).unwrap()));
    }
    if red & REDEF_INT_ARITH == 0 && is_integer(a) && is_float(b) && !mod0 {
        return float_new(float_binop(op, int_to_f64(a), float_val(b)));
    }
    op_call(th, a, name, &[b])
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_add(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    arith(th, a, b, IntOp::Add, sym::PLUS)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_sub(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    arith(th, a, b, IntOp::Sub, sym::MINUS)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_mul(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    arith(th, a, b, IntOp::Mul, sym::MUL)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_div(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    arith(th, a, b, IntOp::Div, sym::DIV)
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_mod(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    arith(th, a, b, IntOp::Mod, sym::MOD)
}
fn cmp_op(th: *mut ThreadHead, a: Value, b: Value, name: Value, f: fn(std::cmp::Ordering) -> bool) -> Value {
    let th = t(th);
    let red = vm().redef;
    if red & REDEF_INT_CMP == 0 && is_integer(a) && is_integer(b) {
        return Value::from_bool(f(int_cmp(a, b)));
    }
    // compat12: an Integer outside +-2**53 is not exact as a double: Integer#<=> is
    let inexact = |v: Value| is_integer(v) && !(v.is_fixnum() && v.as_fixnum().unsigned_abs() < (1u64 << 53));
    if red & REDEF_FLOAT_CMP == 0 && !inexact(a) && !inexact(b) && (is_float(a) && (is_float(b) || is_integer(b)) || red & REDEF_INT_CMP == 0 && is_integer(a) && is_float(b)) {
        let (x, y) = (num_to_f64(a).unwrap(), num_to_f64(b).unwrap());
        return match x.partial_cmp(&y) {
            Some(o) => Value::from_bool(f(o)),
            None => Value::FALSE,
        };
    }
    op_call(th, a, name, &[b])
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_lt(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    cmp_op(th, a, b, sym::LT, |o| o.is_lt())
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_le(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    cmp_op(th, a, b, sym::LE, |o| o.is_le())
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_gt(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    cmp_op(th, a, b, sym::GT, |o| o.is_gt())
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_ge(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    cmp_op(th, a, b, sym::GE, |o| o.is_ge())
}
/// `JDRUBY_SYM_EQ=0`: Symbol == goes through the method lookup (old).
#[inline]
fn sym_eq_fast() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| !std::env::var("JDRUBY_SYM_EQ").is_ok_and(|v| v == "0"))
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_eq(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    let red = vm().redef;
    if red & REDEF_INT_CMP == 0 && a.is_fixnum() && b.is_fixnum() {
        return Value::from_bool(a == b);
    }
    if red & REDEF_FLOAT_CMP == 0 && is_float(a) && is_float(b) {
        return Value::from_bool(float_val(a) == float_val(b));
    }
    // cg27: String#== of two Strings of the same encoding (the builtin s_eq:
    // bytes equal; comparable is trivially true) without a method lookup.
    // REDEF_STRING = String#== redefined; a subclass receiver goes the slow way.
    if red & REDEF_STRING == 0 && a.is_heap() && b.is_heap() && is_string(a) && is_string(b) && class_of(a) == vm().c.string && str_enc(a) == str_enc(b) {
        return Value::from_bool(a == b || rstr(a).s == rstr(b).s);
    }
    // cpx4: Symbol#== (identity) without a method lookup while not redefined
    if red & REDEF_SYMBOL_EQ == 0 && a.is_static_sym() && vm().booted && !trace_on(trace_ev::C_CALL | trace_ev::C_RETURN) && sym_eq_fast() {
        return Value::from_bool(a == b);
    }
    if ident_op(a, sym::EQ) {
        return Value::from_bool(a == b);
    }
    op_call(t(th), a, sym::EQ, &[b])
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_neq(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    let red = vm().redef;
    if red & REDEF_INT_CMP == 0 && a.is_fixnum() && b.is_fixnum() {
        return Value::from_bool(a != b);
    }
    if ident_op(a, sym::NEQ) && ident_op(a, sym::EQ) {
        return Value::from_bool(a != b);
    }
    op_call(t(th), a, sym::NEQ, &[b])
}

// cg27: `==` / `!=` whose receiver's method is a builtin with identity
// semantics (BasicObject#==, Module#==, BasicObject#!= over such an ==):
// nil, Symbol, Class/Module, plain objects. One (globally cached) lookup, no
// frame, no invoke (Rails: ~1.5M such calls per server run went through the
// full dispatch). Off while c_call/c_return are traced. `JDRUBY_IDENT_OP=0`
// disables.
static IDENT_FNS: std::sync::OnceLock<[usize; 3]> = std::sync::OnceLock::new();
pub(crate) fn ident_op(a: Value, name: Value) -> bool {
    let v = vm();
    if !v.booted || trace_on(trace_ev::C_CALL | trace_ev::C_RETURN) {
        return false;
    }
    let fns = IDENT_FNS.get_or_init(|| {
        if std::env::var("JDRUBY_IDENT_OP").is_ok_and(|s| s == "0") {
            return [0; 3];
        }
        let f = |c: Value, n: Value| find_method(c, n).and_then(|m| rme(m).rfn).map_or(0, |f| f as usize);
        [f(v.c.basic_object, sym::EQ), f(v.c.module, sym::EQ), f(v.c.basic_object, sym::NEQ)]
    });
    if fns[0] == 0 {
        return false;
    }
    let Some(me) = find_method(class_of(a), name) else { return false };
    let m = rme(me);
    if m.kind != MeKind::Builtin || m.visi != Visi::Public {
        return false;
    }
    let f = m.rfn.map_or(0, |f| f as usize);
    if name == sym::NEQ { f == fns[2] } else { f == fns[0] || f == fns[1] }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_not(th: *mut ThreadHead, a: Value) -> Value {
    if vm().redef & REDEF_NOT == 0 && (!a.is_heap() || find_method(class_of(a), sym::NOT).is_some_and(|m| rme(m).owner == vm().c.basic_object)) {
        return Value::from_bool(!a.truthy());
    }
    op_call(t(th), a, sym::NOT, &[])
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_aref(th: *mut ThreadHead, a: Value, i: Value) -> Value {
    let red = vm().redef;
    if red & REDEF_ARRAY_INDEX == 0 && is_array(a) && i.is_fixnum() && class_of(a) == vm().c.array && !ary_is_sparse(a) {
        let v = ary(a);
        let mut k = i.as_fixnum();
        if k < 0 {
            k += v.len() as i64;
        }
        return if k >= 0 && (k as usize) < v.len() { v[k as usize] } else { Value::NIL };
    }
    if red & REDEF_HASH_INDEX == 0 && is_hash(a) && class_of(a) == vm().c.hash {
        return unr(hash_aref(t(th), a, i));
    }
    op_call(t(th), a, sym::AREF, &[i])
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_aset(th: *mut ThreadHead, a: Value, i: Value, v: Value) -> Value {
    let red = vm().redef;
    if red & REDEF_ARRAY_INDEX == 0 && is_array(a) && i.is_fixnum() && !is_frozen(a) && class_of(a) == vm().c.array && !ary_is_sparse(a) {
        let x = ary(a);
        let k = i.as_fixnum();
        if k >= 0 && (k as usize) < x.len() {
            x[k as usize] = v;
            wb(a, v);
            return v;
        }
    }
    if red & REDEF_HASH_INDEX == 0 && is_hash(a) && class_of(a) == vm().c.hash {
        return match hash_set(t(th), a, i, v) {
            Ok(()) => v,
            Err(_) => Value::UNDEF,
        };
    }
    let r = op_call(t(th), a, sym::ASET, &[i, v]);
    if r.is_undef() { r } else { v }
}
#[no_mangle]
pub unsafe extern "C" fn jd_rt_op_lshift(th: *mut ThreadHead, a: Value, b: Value) -> Value {
    if vm().redef & REDEF_ARRAY_INDEX == 0 && is_array(a) && !is_frozen(a) && class_of(a) == vm().c.array {
        ary_push(a, b);
        return a;
    }
    op_call(t(th), a, sym::LSHIFT, &[b])
}

/// `jd_rt_core_classes` (jdruby-abi rtfns.rs): table of core classes, filled
/// on first call (after boot). Classes are never freed or moved.
/// Not `#[no_mangle]` yet: the driver (crates/jdruby/src/aot.rs) still
/// exports the same symbol for AOT links; once that copy is deleted, add
/// `#[no_mangle]` here (and on `jd_rt_const_serial`).
pub extern "C" fn jd_rt_core_classes(_th: *mut u8) -> *const u64 {
    use std::sync::OnceLock;
    static T: OnceLock<[u64; jdruby_abi::CORE_CLASS_COUNT]> = OnceLock::new();
    T.get_or_init(|| {
        let c = &vm().c;
        [c.integer.0, c.float.0, c.nil.0, c.true_.0, c.false_.0, c.symbol.0, c.array.0, c.hash.0, c.string.0]
    })
    .as_ptr()
}
/// `jd_rt_const_serial` (jdruby-abi rtfns.rs): the VM lives at a fixed
/// address after boot.
pub extern "C" fn jd_rt_const_serial(_th: *mut u8) -> *const u64 {
    &vm().const_serial as *const u64
}

// ---- symbol table for the JIT ------------------------------------------------------------
macro_rules! syms {
    ($($f:ident),* $(,)?) => {
        /// (name, address) of every runtime entry point.
        pub fn rt_symbols() -> Vec<(&'static str, usize)> {
            vec![$((stringify!($f), $f as *const () as usize)),*]
        }
    };
}
syms! {
    jd_rt_intern, jd_rt_intern_encoded, jd_rt_send, jd_rt_super, jd_rt_super_cc, jd_rt_yield, jd_rt_yield_ret, jd_rt_make_proc, jd_rt_bind_args, jd_rt_arity_error,
    jd_rt_poll, jd_rt_env_new, jd_rt_env_frame, jd_rt_ivar_get, jd_rt_ivar_set, jd_rt_gvar_get, jd_rt_gvar_set, jd_rt_cvar_get,
    jd_rt_cvar_set, jd_rt_const_get, jd_rt_const_get_from, jd_rt_const_get_top, jd_rt_const_set,
    jd_rt_special_get, jd_rt_special_set, jd_rt_def_method, jd_rt_def_smethod, jd_rt_def_class,
    jd_rt_def_module, jd_rt_singleton_class, jd_rt_exec_body, jd_rt_alias, jd_rt_gvar_alias, jd_rt_undef,
    jd_rt_str_new, jd_rt_str_concat, jd_rt_str_to_sym, jd_rt_float_new, jd_rt_int_from_str, jd_rt_array_new,
    jd_rt_splat, jd_rt_array_push, jd_rt_array_concat, jd_rt_hash_new, jd_rt_hash_merge, jd_rt_range_new,
    jd_rt_regexp_new, jd_rt_block_proc, jd_rt_raise, jd_rt_exc_take, jd_rt_exc_match, jd_rt_errinfo_set,
    jd_rt_throw, jd_rt_catch, jd_rt_pending_save, jd_rt_pending_restore, jd_rt_defined, jd_rt_redef_flags,
    jd_rt_op_add, jd_rt_op_sub, jd_rt_op_mul, jd_rt_op_div, jd_rt_op_mod, jd_rt_op_lt, jd_rt_op_le,
    jd_rt_op_gt, jd_rt_op_ge, jd_rt_op_eq, jd_rt_op_neq, jd_rt_op_aref, jd_rt_op_aset, jd_rt_op_lshift,
    jd_rt_op_not, jd_rt_not_implemented, jd_rt_write_barrier, jd_rt_write_barrier_slot, jd_rt_obj_new_c, jd_rt_method_serial,
    jd_rt_core_classes, jd_rt_const_serial, jd_rt_regexp_lit, jd_rt_regexp_once_enter, jd_rt_regexp_once_finish,
    jd_rt_stack_proc_make, jd_rt_stack_proc_exit, jd_rt_blk_pass,
}
use crate::assume::{jd_rt_regexp_lit, jd_rt_regexp_once_enter, jd_rt_regexp_once_finish};

#[no_mangle]
pub unsafe extern "C" fn jd_rt_not_implemented(th: *mut ThreadHead, ptr: *const u8, len: usize) -> Value {
    let m = String::from_utf8_lossy(sl8(ptr, len)).into_owned();
    t(th).raise(vm().c.not_implemented_error, m);
    Value::UNDEF
}

/// Runs a loaded file's compiled top-level function (self = main, data = top
/// cref). For the `require`/`load` loader hook.
pub fn run_loaded(th: &mut Thread, entry: JdFn, _meta: *const FuncMeta) -> R {
    let r = in_compiled(th, |th| unsafe { entry(th.head_ptr(), vm().main_obj, 0, std::ptr::null(), Value::NIL, vm().top_cref) });
    chk(r)
}

// ---- running a program ------------------------------------------------------------------
/// Exit status for a pending top-level object (reports uncaught exceptions).
pub fn handle_toplevel(th: &mut Thread) -> i32 {
    let p = th.clear_pending();
    if is_internal(p, INT_THROW) {
        let t = rthrow(p);
        let msg = if t.kind == THROW_CATCH {
            let s = inspect_str(th, t.tag).unwrap_or_default();
            format!("uncaught throw {}", s)
        } else if t.kind == THROW_BREAK {
            "break from proc-closure".to_string()
        } else if t.kind == THROW_RETURN {
            "unexpected return".to_string()
        } else {
            "unexpected break".to_string()
        };
        let cls = if t.kind == THROW_CATCH { vm().c.uncaught_throw_error } else { vm().c.local_jump_error };
        let e = exc_new(cls, &msg);
        raise_value(th, e);
        th.clear_pending();
        report_exception(th, e);
        return 1;
    }
    if is_exception(p) {
        // at_exit handlers see the exception that ends the program in $! (CRuby errinfo;
        // puma's PID-1 SIGTERM hook reads $!.signm)
        th.errinfo = p;
        if is_a(p, vm().c.system_exit) {
            let s = ivar_get(p, sym::IV_STATUS);
            return if s.is_fixnum() { s.as_fixnum() as i32 } else { 0 };
        }
        // CRuby ruby_cleanup: an uncaught SignalException ends the process by that signal
        // (default action) after at_exit; only Interrupt is reported (puma test_term_exit_code)
        // ... and so does a SystemCallError carrying a signal number (CRuby
        // rb_sys_fail_on_write: Errno::EPIPE on STDOUT has signo SIGPIPE; compat8)
        if is_a(p, vm().c.signal_exception) || (is_a(p, vm().c.system_call_error) && ivar_get(p, intern("__signo")).is_fixnum()) {
            let n = ivar_get(p, intern("__signo"));
            if n.is_fixnum() && n.as_fixnum() > 0 && n.as_fixnum() < 65 {
                if is_a(p, vm().c.interrupt) {
                    report_or_defer(th, p);
                }
                let sig = n.as_fixnum() as i32;
                EXIT_SIGNAL.store(sig, std::sync::atomic::Ordering::Relaxed);
                return 128 + sig;
            }
        }
        report_or_defer(th, p);
        return 1;
    }
    1
}
/// While set (run_main, the program's own uncaught exception), the report is kept in the
/// hidden global `$%exit_exc` and printed after the at_exit handlers ran, as CRuby
/// (error_print in ruby_cleanup comes after rb_ec_exec_end_proc).
static DEFER_REPORT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn report_or_defer(th: &mut Thread, e: Value) {
    if DEFER_REPORT.load(std::sync::atomic::Ordering::Relaxed) {
        let _ = gvar_set(th, intern("$%exit_exc"), e);
    } else {
        report_exception(th, e);
    }
}
/// Runs `at_exit` handlers (last registered first).
pub fn run_at_exit(th: &mut Thread, mut status: i32) -> i32 {
    while let Some(p) = vm().at_exit.pop() {
        if call_proc(th, p, &[], Value::NIL).is_err() {
            status = handle_toplevel(th);
        }
    }
    status
}
pub fn shutdown(th: &mut Thread) {
    let hooks = vm().shutdown_hooks.clone();
    for h in hooks {
        h(th);
    }
    if std::env::var_os("JDRUBY_MEM_STATS").is_some() {
        eprintln!("{}", jdruby_gc::mem_report());
        eprintln!("{}", crate::class::class_mem_stats());
    }
    if std::env::var_os("JDRUBY_ALLOC_STATS").is_some() {
        // JDRUBY_ALLOC_STATS_TOP=n: number of sites listed (default 30)
        let top = std::env::var("JDRUBY_ALLOC_STATS_TOP").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
        eprint!("{}", jdruby_gc::alloc_stats_report(top));
    }
    if std::env::var_os("JDRUBY_GC_STATS").is_some() {
        let s = jdruby_gc::stats();
        eprintln!(
            "JDGC: young={} young_slices={} full={} pause_total={:.1}ms max={:.2}ms alloc_objs={} alloc_mb={:.1} freed={} finalized={} live_mb={:.1} heap_mb={:.1} large_mb={:.1} ext_mb={:.1} blocks={} released_blocks={} peak_heap_mb={:.1} growth={}",
            s.young_collections,
            s.young_slices,
            s.full_collections,
            s.total_pause_ns as f64 / 1e6,
            s.max_pause_ns as f64 / 1e6,
            s.allocated_objects,
            s.allocated_bytes as f64 / 1048576.0,
            s.freed_objects,
            s.finalized_objects,
            s.live_bytes as f64 / 1048576.0,
            s.heap_bytes as f64 / 1048576.0,
            s.large_bytes as f64 / 1048576.0,
            s.external_bytes as f64 / 1048576.0,
            s.blocks,
            s.released_blocks,
            s.peak_heap_bytes as f64 / 1048576.0,
            s.growth_pct
        );
        print_gc_histogram(&s);
        eprintln!("{}", jdruby_gc::census());
    }
}

/// Pause histogram per kind, phase times, mutator utilisation and allocation
/// throughput (JDRUBY_GC_STATS=1).
fn print_gc_histogram(s: &jdruby_gc::Stats) {
    let log = jdruby_gc::pause_log();
    if s.pause_count > log.len() as u64 {
        eprintln!("JDGC pause histograms cover the latest {} of {} pauses", log.len(), s.pause_count);
    }
    let wall = vm_start().elapsed().as_secs_f64();
    let line = |name: &str, mut v: Vec<u64>| {
        if v.is_empty() {
            return;
        }
        v.sort_unstable();
        let q = |p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)] as f64 / 1e6;
        let tot: u64 = v.iter().sum();
        eprintln!(
            "JDGC pauses {name:<6} n={:<6} p50={:.3}ms p99={:.3}ms max={:.3}ms total={:.1}ms",
            v.len(),
            q(0.5),
            q(0.99),
            *v.last().unwrap() as f64 / 1e6,
            tot as f64 / 1e6
        );
    };
    line("all", log.iter().map(|p| p.1).collect());
    for (k, name) in jdruby_gc::PAUSE_NAMES.iter().enumerate() {
        line(name, log.iter().filter(|p| p.0 as usize == k).map(|p| p.1).collect());
    }
    let phases: Vec<String> =
        jdruby_gc::PHASE_NAMES.iter().zip(s.phase_ns.iter()).map(|(n, ns)| format!("{n}={:.1}", *ns as f64 / 1e6)).collect();
    eprintln!("JDGC phases_ms {}", phases.join(" "));
    let pause = s.total_pause_ns as f64 / 1e9;
    eprintln!(
        "JDGC wall={:.3}s mutator_util={:.1}% mutator_gc_ms={:.1} alloc_rate={:.0}MB/s verified={}",
        wall,
        if wall > 0.0 { 100.0 * (1.0 - pause / wall) } else { 100.0 },
        // GC work on the mutator's clock: pauses + lazy sweeping in its slow paths
        (s.total_pause_ns + s.phase_ns[jdruby_gc::PH_LAZY_SWEEP]) as f64 / 1e6,
        if wall > 0.0 { s.allocated_bytes as f64 / 1048576.0 / wall } else { 0.0 },
        s.verified
    );
}

pub(crate) fn vm_start() -> std::time::Instant {
    static T: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *T.get_or_init(std::time::Instant::now)
}
/// Runs the top-level function (`self` = main, `data` = top cref), reports an
/// uncaught exception in CRuby format, runs `at_exit`, flushes, and returns
/// the process exit status.
pub fn run_main(entry: JdFn, meta: *const FuncMeta) -> i32 {
    let th = main_thread();
    if !meta.is_null() && unsafe { (*meta).env_slots } != 0 {
        MAIN_ENV_OWNER.with(|p| p.set(meta));
    }
    let r = in_compiled(th, |th| unsafe { entry(th.head_ptr(), vm().main_obj, 0, std::ptr::null(), Value::NIL, vm().top_cref) });
    MAIN_ENV_OWNER.with(|p| p.set(std::ptr::null()));
    finish_main(th, r.is_undef())
}
/// Run the same exit protocol for a returned script and a failed startup,
/// including hooks registered by libraries before the script was parsed.
pub fn finish_main(th: &mut Thread, failed: bool) -> i32 {
    let mut status = 0;
    if failed {
        DEFER_REPORT.store(true, std::sync::atomic::Ordering::Relaxed);
        status = handle_toplevel(th);
        DEFER_REPORT.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    status = run_at_exit(th, status);
    if let Some(terminate) = crate::sched::TERMINATE_THREADS.get() {
        terminate(th);
    }
    let deferred = gvar_raw("$%exit_exc");
    if is_exception(deferred) {
        let _ = gvar_set(th, intern("$%exit_exc"), Value::NIL);
        report_exception(th, deferred);
    }
    shutdown(th);
    let sig = EXIT_SIGNAL.load(std::sync::atomic::Ordering::Relaxed);
    // also when an at_exit handler called exit(n) afterwards (CRuby: still the signal)
    if sig != 0 {
        die_by_signal(sig);
    }
    status
}
/// Signal number of the uncaught SignalException that ends the program (0: none).
static EXIT_SIGNAL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// Re-raise `sig` with its default action (the exit status shows "killed by sig");
/// returns only if the signal does not terminate (then the caller exits 128+sig).
fn die_by_signal(sig: i32) {
    #[cfg(unix)]
    unsafe {
        extern "C" {
            fn signal(sig: i32, h: usize) -> usize;
            fn raise(sig: i32) -> i32;
            fn sigprocmask(how: i32, set: *const u64, old: *mut u64) -> i32;
        }
        signal(sig, 0 /* SIG_DFL */);
        let set: [u64; 16] = { let mut s = [0u64; 16]; s[0] = 1u64 << (sig - 1); s };
        sigprocmask(1 /* SIG_UNBLOCK */, set.as_ptr(), std::ptr::null_mut());
        raise(sig);
    }
}

/// `require`-style loading through the CLI loader: resolves `name` against
/// `$LOAD_PATH`, skips already-loaded features, returns true if loaded now.
static GEMS_DISABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static GEMS_BOOTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `--disable-gems` (CLI): RubyGems is never booted implicitly.
pub fn set_gems_disabled(off: bool) {
    GEMS_DISABLED.store(off, std::sync::atomic::Ordering::Relaxed);
}
/// Boots RubyGems (`require "rubygems"`) unless disabled, already loaded or booting.
/// Returns true if it was booted by this call. For the CLI: call it before the main
/// script when GEM_HOME/GEM_PATH/BUNDLE_GEMFILE is set or for gem/bundle/-S.
pub fn rubygems_boot(th: &mut Thread) -> R<bool> {
    use std::sync::atomic::Ordering::Relaxed;
    if GEMS_DISABLED.load(Relaxed) || GEMS_BOOTING.load(Relaxed) || const_get_own(vm().c.object, intern("Gem")).is_some() {
        return Ok(false);
    }
    if resolve_feature("rubygems").is_none() {
        return Ok(false);
    }
    GEMS_BOOTING.store(true, Relaxed);
    let r = require(th, "rubygems");
    GEMS_BOOTING.store(false, Relaxed);
    r?;
    Ok(true)
}
pub fn require(th: &mut Thread, name: &str) -> R<bool> {
    if let Some(f) = vm().builtin_features.get(name.trim_end_matches(".rb")).copied() {
        let key = format!("{}.rb", name.trim_end_matches(".rb"));
        if feature_loaded(&key) {
            return Ok(false);
        }
        add_feature(&key);
        f(th)?;
        return Ok(true);
    }
    // tilde expansion (CRuby expands `~/x` before searching and storing)
    let expanded;
    let name = match (name.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(h)) => {
            expanded = format!("{}/{}", h.trim_end_matches('/'), rest);
            expanded.as_str()
        }
        _ => name,
    };
    // already provided under this exact feature name, or found through a $LOAD_PATH
    // entry (CRuby rb_feature_p: a later $LOAD_PATH change does not load it again)
    if feature_provided_by_name(name) {
        // provided by a load another thread is still running: wait for it (it may
        // fail and un-provide the feature)
        if !wait_feature_lock(th, name)? || feature_provided_by_name(name) {
            circular_warn(th, name)?;
            return Ok(false);
        }
    }
    let (path, shown) = match resolve_feature_paths(Some(th), name)? {
        Some(p) => p,
        None => {
            // a non-extensioned or C-extension feature recorded as given
            if [name.to_string(), format!("{name}.so"), format!("{name}.rb")].iter().any(|n| feature_loaded(n)) {
                return Ok(false);
            }
            // lazy RubyGems (main's decision 23020): a require that finds no file boots
            // RubyGems once and retries through its Kernel#require (gem activation)
            if rubygems_boot(th)? {
                return Ok(call(th, vm().main_obj, intern("require"), &[str_from(name)])?.truthy());
            }
            let e = exc_new(vm().c.load_error, &format!("cannot load such file -- {}", name));
            ivar_set_raw(e, intern("@path"), str_from(name));
            return Err(raise_value(th, e));
        }
    };
    wait_feature_lock(th, &path)?;
    circular_warn(th, &path)?;
    // loaded, or being loaded by this thread (circular require: false, as CRuby)
    if feature_loaded(&path) || feature_loading(&path) {
        return Ok(false);
    }
    load_feature_as(th, &path, shown.as_deref().unwrap_or(&path))?;
    Ok(true)
}
/// The expanded (lexically normalized, symlinks kept) path of an absolute / `./` / `../`
/// require name whose file resolved to `real`, when it differs from `real`.
fn shown_path(name: &str, real: &str) -> Option<String> {
    use std::path::{Component, Path, PathBuf};
    let rel = name.starts_with("./") || name.starts_with("../");
    if !(Path::new(name).is_absolute() || rel) {
        return None;
    }
    let base = if rel { std::env::current_dir().ok()?.join(name) } else { PathBuf::from(name) };
    let mut out = PathBuf::new();
    for c in base.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    let s = out.to_string_lossy().into_owned();
    (s != real).then_some(s)
}
/// CRuby's verbose-mode warning for requiring a feature this thread is loading.
fn circular_warn(th: &mut Thread, path: &str) -> R<()> {
    if feature_loading(path) && gvar_raw("$VERBOSE").truthy() {
        let site = backtrace(th, 0).first().map(|l| l.split(":in ").next().unwrap_or(l).to_string());
        let pre = site.map(|s| format!("{}: ", s)).unwrap_or_default();
        let msg = format!("{pre}warning: loading in progress, circular require considered harmful - {path}\n");
        call(th, vm().c.warning, intern("warn"), &[str_from(msg)])?;
    }
    Ok(())
}
/// `name` (as passed to require) is already in $LOADED_FEATURES: literally (with its
/// extension, or as `name.rb`), expanded against the cwd for `./` `../` names, or as
/// `<dir>/<name>[.rb|.so]` for a current `$LOAD_PATH` entry `dir`.
fn feature_provided_by_name(name: &str) -> bool {
    use std::path::Path;
    let f = feature_list();
    let feats: Vec<Vec<u8>> = ary(f).iter().filter(|x| is_string(**x)).map(|&x| rstr(x).s.to_vec()).collect();
    if feats.is_empty() {
        return false;
    }
    let has = |p: &str| feats.iter().any(|x| x.as_slice() == p.as_bytes());
    let has_ext = [".rb", ".so", ".bundle"].iter().any(|e| name.ends_with(e));
    if has(name) && has_ext || has(&format!("{name}.rb")) {
        return true;
    }
    let exts: &[&str] = if has_ext { &[""] } else { &[".rb", ".so"] };
    if Path::new(name).is_absolute() {
        return false;
    }
    if name.starts_with("./") || name.starts_with("../") {
        if let Ok(cwd) = std::env::current_dir() {
            for e in exts {
                let p = cwd.join(format!("{name}{e}"));
                if has(&canon(&p)) {
                    return true;
                }
            }
        }
        return false;
    }
    // only features ending in /name.ext can match: their directories are compared with
    // the $LOAD_PATH entries (raw and canonical) - no syscalls in the common case
    let tails: Vec<String> = exts.iter().map(|e| format!("/{name}{e}")).collect();
    let dirs: Vec<&[u8]> = feats
        .iter()
        .filter_map(|x| tails.iter().find(|t| x.ends_with(t.as_bytes())).map(|t| &x[..x.len() - t.len()]))
        .collect();
    if dirs.is_empty() {
        return false;
    }
    let lp = gvar_raw("$LOAD_PATH");
    if !is_array(lp) {
        return false;
    }
    for d in ary(lp).iter().filter(|d| is_string(**d)).map(|&d| str_lossy(d)) {
        let raw = d.trim_end_matches('/');
        if dirs.iter().any(|x| *x == raw.as_bytes()) {
            return true;
        }
        let c = canon(Path::new(&d));
        if dirs.iter().any(|x| *x == c.as_bytes()) {
            return true;
        }
    }
    false
}
pub fn load_file(th: &mut Thread, path: &str) -> R<()> {
    match vm().loader {
        Some(l) => l(th, path).map(|_| ()),
        None => Err(th.raise(vm().c.load_error, format!("cannot load such file -- {} (no loader installed)", path))),
    }
}
// Features being required right now (CRuby's loading table).
// Entries are (path, requiring thread).
static LOADING: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());
/// `p` (a resolved path) is in $LOADED_FEATURES or being required right now.
pub fn feature_provided(p: &str) -> bool {
    feature_loading(p) || feature_loaded(p)
}
/// Some file is being required right now (by any thread).
pub fn features_loading() -> bool {
    !LOADING.lock().unwrap().is_empty()
}
pub fn feature_loading(p: &str) -> bool {
    LOADING.lock().unwrap().iter().any(|x| x.0 == p)
}
/// `p` is being required by a thread other than the current one.
fn feature_loading_elsewhere(p: &str) -> bool {
    let me = crate::sched::sched_current().0;
    LOADING.lock().unwrap().iter().any(|x| x.0 == p && x.1 != me)
}
/// CRuby's per-feature require lock: a thread requiring a feature another thread is
/// loading right now blocks until that load finishes. Returns true if it waited.
fn wait_feature_lock(th: &mut Thread, path: &str) -> R<bool> {
    if !feature_loading_elsewhere(path) {
        return Ok(false);
    }
    crate::sched::sched_wait(th, &mut || !feature_loading_elsewhere(path), None)?;
    Ok(true)
}
/// Loads `path` and provides it once the file ran (CRuby: a feature enters
/// $LOADED_FEATURES after its load; while it runs the loading table marks it, so a file is
/// not in $LOADED_FEATURES during its own load and its nested requires come first:
/// zeitwerk reads $LOADED_FEATURES.last after a require). compat3.
/// Load the file `path` (realpath: the loading-table / dedup key) recorded in
/// $LOADED_FEATURES and run as `shown` (compat4).
fn load_feature_as(th: &mut Thread, path: &str, shown: &str) -> R<()> {
    LOADING.lock().unwrap().push((path.to_string(), crate::sched::sched_current().0));
    let r = load_file(th, shown);
    {
        let mut l = LOADING.lock().unwrap();
        if let Some(i) = l.iter().rposition(|x| x.0 == path) {
            l.remove(i);
        }
    }
    if r.is_ok() && !feature_loaded(path) {
        add_feature(shown);
        if shown != path {
            SHOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(path.to_string(), shown.to_string());
        }
    }
    r
}
/// realpath -> the different path it was recorded under in $LOADED_FEATURES (`load_feature_as`).
static SHOWN: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);
fn feature_list() -> Value {
    let f = gvar_raw("$LOADED_FEATURES");
    if is_array(f) {
        f
    } else {
        let a = ary_new(vec![]);
        gvar_define("$LOADED_FEATURES", a, None, None);
        gvar_alias(intern("$\""), intern("$LOADED_FEATURES"));
        a
    }
}
fn feature_loaded(p: &str) -> bool {
    let has = |p: &str| ary(feature_list()).iter().any(|&x| is_string(x) && rstr(x).s == p.as_bytes());
    if has(p) {
        return true;
    }
    // recorded under its non-realpath name, and that entry is still there (code that
    // deletes it from $LOADED_FEATURES makes the file loadable again, as in CRuby)
    let shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(p).cloned());
    shown.is_some_and(|s| has(&s))
}
fn add_feature(p: &str) {
    ary_push(feature_list(), str_from(p));
}
pub fn resolve_feature(name: &str) -> Option<String> {
    resolve_feature_paths(None, name).ok().flatten().map(|(real, _)| real)
}
/// Return the canonical loading-table key and, for a symlink, the expanded
/// path used for __FILE__ and $LOADED_FEATURES. Only the $LOAD_PATH entry
/// itself is canonicalized. A lookup without a thread cannot call #to_path.
fn resolve_feature_paths(th: Option<&mut Thread>, name: &str) -> R<Option<(String, Option<String>)>> {
    // explicit extension, else CRuby order (rb_find_file_ext): extensions
    // outer, $LOAD_PATH dirs inner, so name.rb anywhere beats an earlier name.so
    let exts: &[&str] = if [".rb", ".so", ".bundle"].iter().any(|e| name.ends_with(e)) { &[""] } else { &[".rb", ".so"] };
    find_load_file(th, name, exts)
}
fn find_load_file(th: Option<&mut Thread>, name: &str, exts: &[&str]) -> R<Option<(String, Option<String>)>> {
    use std::path::Path;
    let found = |dir: Option<&Path>, e: &str| {
        let f = format!("{name}{e}");
        let p = match dir {
            Some(d) => d.join(&f),
            None => Path::new(&f).to_path_buf(),
        };
        if let Some(d) = dir {
            if !lp_may_exist(d, &f) {
                return None;
            }
        }
        if !(p.to_str().and_then(crate::vfs::get).is_some() || p.is_file()) {
            return None;
        }
        let real = canon(&p);
        let shown = match dir {
            None => shown_path(&f, &real),
            Some(d) if p != Path::new(&real) => {
                let path = Path::new(&canon(d)).join(&f);
                shown_path(&path.to_string_lossy(), &real)
            }
            _ => None,
        };
        Some((real, shown))
    };
    if Path::new(name).is_absolute() || name.starts_with("./") || name.starts_with("../") {
        return Ok(exts.iter().find_map(|e| found(None, e)));
    }
    let lp = gvar_raw("$LOAD_PATH");
    if is_array(lp) {
        let dirs: Vec<String> = if let Some(th) = th.filter(|_| ary_ref(lp).iter().any(|&v| !is_string(v))) {
            let _g = root_scope();
            let entries = ary_ref(lp).to_vec();
            root_all(&entries);
            let mut dirs = Vec::with_capacity(entries.len());
            for v in entries {
                let d = if !is_string(v) && respond_to(v, intern("to_path"), true) {
                    call(th, v, intern("to_path"), &[])?
                } else {
                    v
                };
                dirs.push(expect_string(th, d)?);
            }
            dirs
        } else {
            ary_ref(lp).iter().filter(|d| is_string(**d)).map(|&d| str_lossy(d)).collect()
        };
        for e in exts {
            for d in dirs.iter() {
                if let Some(f) = found(Some(Path::new(d)), e) {
                    return Ok(Some(f));
                }
            }
        }
    }
    Ok(None)
}
/// `Kernel#load` lookup (CRuby rb_find_file): the name exactly as given (no extension added),
/// relative names searched in `$LOAD_PATH` (e.g. `load "active_record/railties/databases.rake"`).
pub fn resolve_load_path(name: &str) -> Option<String> {
    lookup_load_path(None, name).ok().flatten()
}
pub fn resolve_load_path_for(th: &mut Thread, name: &str) -> R<Option<String>> {
    lookup_load_path(Some(th), name)
}
fn lookup_load_path(th: Option<&mut Thread>, name: &str) -> R<Option<String>> {
    if std::path::Path::new(name).is_absolute() || name.starts_with("./") || name.starts_with("../") {
        return Ok(None);
    }
    if let Some(rest) = name.strip_prefix("~/") {
        return Ok(std::env::var("HOME").ok().map(|h| format!("{}/{}", h.trim_end_matches('/'), rest)));
    }
    Ok(find_load_file(th, name, &[""])?.map(|(real, shown)| shown.unwrap_or(real)))
}
pub fn canon(p: &std::path::Path) -> String {
    if let Some(c) = p.to_str().and_then(crate::vfs::canon) {
        return c;
    }
    // cg25: realpath of the directory once per directory (glibc realpath
    // does one readlink per path component: 38k readlinks per Rails boot),
    // then only an lstat of the file itself
    if lp_cache_on() {
        if let (Some(dir), Some(name)) = (p.parent(), p.file_name()) {
            // only installed directories (the lp_may_exist rule): app / tmp directories may
            // be removed and re-created as symlinks while running, which made a cached
            // realpath stale (compat3's $LOADED_FEATURES attempt broke zeitwerk on it)
            let ds = dir.to_string_lossy();
            let installed = ds.contains("/gems/") || ds.contains("/stdlib") || ds.contains("/lib/ruby/");
            if installed && dir.is_absolute() && name != ".." && name != "." {
                if let Ok(m) = std::fs::symlink_metadata(p) {
                    if !m.file_type().is_symlink() {
                        let mut g = CANON_DIRS.lock().unwrap_or_else(|e| e.into_inner());
                        let c = g.get_or_insert_with(Default::default).entry(dir.to_path_buf()).or_insert_with(|| std::fs::canonicalize(dir).ok()).clone();
                        drop(g);
                        if let Some(c) = c {
                            return c.join(name).to_string_lossy().into_owned();
                        }
                    }
                }
            }
        }
    }
    std::fs::canonicalize(p).map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string_lossy().into_owned())
}

// ---- load-path lookup cache (cg25) ------------------------------------------
//
// A Rails boot resolved ~1,700 features with ~30k failed stats: every
// `require "active_record/x"` stats `<dir>/active_record/x.rb` in each of the
// ~50 $LOAD_PATH entries before the right one. For INSTALLED directories
// (paths with /gems/, /stdlib or /lib/ruby/: the same rule as the lazy-def
// source re-read, crates/jdruby driver.rs `LazySrc::for_file`), the first
// component of the feature is looked up in a one-time listing of the
// directory, so a load-path entry without it costs no syscall. App and other
// directories are stat'ed as before (files may appear while running).
// Directory realpaths are cached for `canon` (directories are not renamed
// while a program runs). `JDRUBY_LP_CACHE=0` turns both off.

fn lp_cache_on() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_LP_CACHE").as_deref() != Ok("0"))
}

static CANON_DIRS: std::sync::Mutex<Option<std::collections::HashMap<std::path::PathBuf, Option<std::path::PathBuf>>>> = std::sync::Mutex::new(None);
#[allow(clippy::type_complexity)]
static LP_LISTS: std::sync::Mutex<Option<std::collections::HashMap<std::path::PathBuf, Option<std::collections::HashSet<std::ffi::OsString>>>>> = std::sync::Mutex::new(None);

/// False when `dir/rel` certainly does not exist (installed `dir` whose
/// listing lacks the first component of `rel`).
fn lp_may_exist(dir: &std::path::Path, rel: &str) -> bool {
    if !lp_cache_on() || crate::vfs::get(&dir.to_string_lossy()).is_some() {
        return true;
    }
    let ds = dir.to_string_lossy();
    if !(dir.is_absolute() && (ds.contains("/gems/") || ds.contains("/stdlib") || ds.contains("/lib/ruby/"))) {
        return true;
    }
    let first = rel.split('/').next().unwrap_or(rel);
    if first.is_empty() || first == "." || first == ".." {
        return true;
    }
    let mut g = LP_LISTS.lock().unwrap_or_else(|e| e.into_inner());
    let l = g.get_or_insert_with(Default::default).entry(dir.to_path_buf()).or_insert_with(|| {
        std::fs::read_dir(dir).ok().map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name()).collect())
    });
    match l {
        Some(s) => s.contains(std::ffi::OsStr::new(first)),
        // unreadable / missing: let the stat decide, as before
        None => true,
    }
}
/// `require_relative`: relative to the file of the calling frame.
pub fn require_relative(th: &mut Thread, name: &str) -> R<bool> {
    use std::path::{Component, Path, PathBuf};
    let (file, _) = current_location(th);
    let source = source_realpath(&file).unwrap_or(file);
    let source = Path::new(&source);
    let base = source.parent().unwrap_or(source);
    let target = base.join(name);
    let path = if target.is_absolute() { target } else { std::env::current_dir().unwrap_or_default().join(target) };
    // Normalize before testing existence, even if the directory before
    // ".." is only a display name supplied to eval.
    let mut full = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => { full.pop(); }
            Component::CurDir => {}
            part => full.push(part.as_os_str()),
        }
    }
    let shown = full.to_string_lossy().into_owned();
    let Some((real, alias)) = resolve_feature_paths(Some(th), &shown)? else {
        let e = exc_new(vm().c.load_error, &format!("cannot load such file -- {}", shown));
        ivar_set_raw(e, intern("@path"), str_from(&shown));
        return Err(raise_value(th, e));
    };
    wait_feature_lock(th, &real)?;
    circular_warn(th, &real)?;
    if feature_loaded(&real) || feature_loading(&real) {
        return Ok(false);
    }
    load_feature_as(th, &real, alias.as_deref().unwrap_or(&real))?;
    Ok(true)
}

// ---- trace hooks (TracePoint / set_trace_func) -------------------------------------
//
// `TRACE_MASK` combines TracePoint events and allocation tracing; 0 (the
// state of every program that never enables one) makes each fire site a
// single relaxed load and branch. The Ruby side (lib/jdruby/tracepoint.rb)
// installs a dispatcher per Ractor with `__jd_trace_set(mask, proc)`; events call
// it as `dispatcher.(event, path, lineno, method_id, defined_class, self,
// value)`. A suspended hook must not expose its frame to another stack.
pub use jdruby_abi::trace_ev;
pub static TRACE_MASK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
// Compiled allocation fast paths skip JDGC's per-object observer. Use the
// same interpreter fallback as TracePoint, without emitting a Ruby event.
const TRACE_ALLOCATIONS: u32 = 1 << 31;
#[derive(Default)]
pub(crate) struct TraceContext {
    inside: bool,
    frame: *mut Frame,
    registers: *mut TraceRegisters,
    /// The current dispatcher's arguments, rooted by trace_fire.
    args: [Value; 8],
}
pub(crate) struct TraceHooks {
    mask: u32,
    dispatcher: Value,
    points: Value,
    trace_funcs: Value,
}
impl TraceHooks {
    fn empty() -> Self {
        Self { mask: 0, dispatcher: Value::NIL, points: Value::NIL, trace_funcs: Value::NIL }
    }
    pub(crate) fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        v.visit_slot(&mut self.dispatcher);
        v.visit_slot(&mut self.points);
        v.visit_slot(&mut self.trace_funcs);
    }
}
pub fn trace_state(funcs: bool) -> Value {
    let id = current_ractor_id();
    if let Some(hooks) = vm().trace_hooks.get(&id) {
        let list = if funcs { hooks.trace_funcs } else { hooks.points };
        if !list.is_nil() {
            return list;
        }
    }
    let list = if funcs { hash_new() } else { ary_new(Vec::new()) };
    let hooks = vm().trace_hooks.entry(id).or_insert_with(TraceHooks::empty);
    if funcs {
        hooks.trace_funcs = list;
    } else {
        hooks.points = list;
    }
    list
}
#[inline(always)]
pub fn trace_on(ev: u32) -> bool {
    TRACE_MASK.load(std::sync::atomic::Ordering::Relaxed) & ev != 0
}
/// Installs the dispatcher and the event mask (mask 0 = tracing off).
pub fn trace_set(mask: u32, dispatcher: Value) {
    let hooks = vm().trace_hooks.entry(current_ractor_id()).or_insert_with(TraceHooks::empty);
    hooks.mask = mask;
    hooks.dispatcher = dispatcher;
    trace_sync_masks();
}
pub fn trace_ractor_end(id: usize) {
    if vm().trace_hooks.remove(&id).is_some_and(|hooks| hooks.mask != 0) {
        trace_sync_masks();
    }
}
fn trace_sync_masks() {
    // Compiled code needs the union of enabled events. The slow path below
    // checks the individual mask before constructing the Ruby event data.
    let mask = vm().trace_hooks.values().fold(0, |m, hooks| m | hooks.mask);
    update_trace_mask(!TRACE_ALLOCATIONS, mask);
}
pub fn trace_allocations_set(on: bool) {
    update_trace_mask(TRACE_ALLOCATIONS, if on { TRACE_ALLOCATIONS } else { 0 });
}
fn update_trace_mask(bits: u32, mask: u32) {
    use std::sync::atomic::Ordering::SeqCst;
    let update = |old| (old & !bits) | (mask & bits);
    let old = TRACE_MASK.fetch_update(SeqCst, SeqCst, |old| Some(update(old))).unwrap();
    let mask = update(old);
    // cg25: on every change, not only 0 <-> non-0: with a tier-neutral
    // TracePoint already on (Rails dev keeps a :raise one), enabling :line
    // must still send compiled code back to the interpreter (the hook
    // decides from the mask which events need that)
    if old != mask {
        if let Some(h) = TRACE_HOOK.get() {
            h(mask != 0);
        }
    }
}
/// Called when tracing switches on (true) or off: the interpreter sends
/// calls of compiled methods back to itself while tracing (set by the CLI).
pub static TRACE_HOOK: std::sync::OnceLock<fn(bool)> = std::sync::OnceLock::new();
/// Sets the "inside a hook" flag of this thread (`TracePoint.allow_reentry`); returns the old one.
pub fn trace_set_in(on: bool) -> bool {
    std::mem::replace(&mut trace_context().inside, on)
}
pub fn trace_arg(index: usize) -> Option<Value> {
    let context = trace_context();
    if !context.inside || context.args[0].is_nil() {
        return None;
    }
    context.args.get(index).copied()
}
/// Frame of the event being delivered (for `TracePoint#binding`).
pub fn trace_frame() -> *mut Frame {
    trace_context().frame
}
struct TraceRegisters {
    frame: *mut Frame,
    registers: *mut Value,
    count: usize,
    locals: &'static [(u32, String)],
    binding: Value,
}
impl TraceRegisters {
    fn local(&self, reg: u32) -> Value {
        let value = unsafe { *self.registers.add(reg as usize) };
        if value.is_undef() { Value::NIL } else { block_escape(value) }
    }

    /// A Binding saved by a callback follows subsequent assignments even
    /// when the TracePoint did not subscribe to the return event.
    fn refresh(&self) {
        if !self.binding.is_nil() {
            for (reg, name) in self.locals {
                if (*reg as usize) < self.count {
                    binding_local_set(self.binding, intern(name), self.local(*reg));
                }
            }
        }
    }
}
/// Materialize register locals only if the callback asks for a binding.
/// The interpreter keeps the registers alive throughout dispatch.
pub fn trace_binding() -> Value {
    let frame = trace_frame();
    if frame.is_null() {
        return Value::NIL;
    }
    let registers = trace_context().registers;
    let Some(state) = (unsafe { registers.as_mut() }).filter(|state| state.frame == frame) else {
        return binding_of_frame(frame);
    };
    if state.binding.is_nil() {
        let _g = root_scope();
        let binding = root(binding_of_frame(frame));
        let mut locals = Vec::with_capacity(state.locals.len());
        for (reg, name) in state.locals {
            if (*reg as usize) < state.count {
                locals.push((intern(name), root(state.local(*reg))));
            }
        }
        binding_add_locals(binding, &locals);
        state.binding = binding;
    }
    // Each request gets its own Binding object. The lexical environments
    // are shared, while extra locals created by eval belong to that binding.
    let copy = binding_payload(state.binding).unwrap().clone_payload().unwrap();
    typed_new(vm().c.binding, Kind::Binding, copy)
}
/// Like jd_rt_trace, but the interpreter supplies the current activation's
/// register file so TracePoint#binding can read and update uncaptured locals.
pub unsafe fn trace_interpreted(
    th: *mut ThreadHead, ev: u32, fr: *mut Frame, value: Value,
    registers: *mut Value, count: usize, locals: &'static [(u32, String)],
    binding: &mut Value,
) -> Value {
    if locals.is_empty() {
        return jd_rt_trace(th, ev, fr, value);
    }
    let mut state = TraceRegisters { frame: fr, registers, count, locals, binding: *binding };
    state.refresh();
    if !trace_on(ev) {
        return Value::NIL;
    }
    let old = std::mem::replace(&mut trace_context().registers, &mut state);
    let result = jd_rt_trace(th, ev, fr, value);
    trace_context().registers = old;
    if !state.binding.is_nil() {
        *binding = state.binding;
        for (reg, name) in locals {
            if (*reg as usize) < count {
                if let Some(v) = binding_local_get(state.binding, intern(name)) {
                    let slot = registers.add(*reg as usize);
                    // A missing optional argument is nil to the callback but
                    // still needs its default computed by the prologue.
                    if !(*slot).is_undef() || !v.is_nil() {
                        *slot = v;
                    }
                }
            }
        }
    }
    result
}
/// Method entry of the method `fr` runs in (builtin, method or block home).
fn trace_me(fr: *mut Frame) -> Value {
    if fr.is_null() {
        return Value::NIL;
    }
    let fr = unsafe { &*fr };
    if is_internal(fr.data, INT_ME) {
        return fr.data;
    }
    if !fr.meta.is_null() && matches!(unsafe { (*fr.meta).kind }, FuncKind::Block | FuncKind::Lambda) && is_proc(fr.data) {
        let me = rproc(fr.data).home_me;
        if is_internal(me, INT_ME) {
            return me;
        }
    }
    Value::NIL
}
/// Delivers event `ev` for frame `fr` with `value` (return value, raised
/// exception, class or nil). Err when the hook raised.
pub fn trace_fire(th: &mut Thread, ev: u32, fr: *mut Frame, value: Value) -> R<()> {
    if !trace_on(ev) || trace_context().inside {
        return Ok(());
    }
    let Some(hooks) = vm().trace_hooks.get(&current_ractor_id()).filter(|h| h.mask & ev != 0) else {
        return Ok(());
    };
    let _g = root_scope();
    let disp = root(hooks.dispatcher);
    let saved = root(th.head.pending);
    let errinfo = root(th.errinfo);
    root(value);
    let (file, line) = current_location(th);
    let me = trace_me(fr);
    let (mid, klass) = if is_internal(me, INT_ME) { (rme(me).name, rme(me).owner) } else { (Value::NIL, Value::NIL) };
    let self_ = if fr.is_null() { vm().main_obj } else { unsafe { (*fr).self_ } };
    let name = intern(trace_ev::NAMES[ev.trailing_zeros() as usize]);
    th.head.pending = Value::NIL;
    trace_context().inside = true;
    let pfr = std::mem::replace(&mut trace_context().frame, fr);
    // definition line of the running code (TracePoint#enable(target:))
    let code_line = if fr.is_null() || unsafe { (*fr).meta.is_null() } { Value::NIL } else { Value::fixnum(unsafe { (*(*fr).meta).line } as i64) };
    let args = [name, str_from(file), Value::fixnum(line as i64), mid, klass, self_, value, code_line];
    root(args[1]);
    let previous = std::mem::replace(&mut trace_context().args, args);
    let r = call_proc(th, disp, &args, Value::NIL);
    trace_context().args = previous;
    trace_context().frame = pfr;
    trace_context().inside = false;
    th.errinfo = errinfo;
    match r {
        Ok(_) => {
            th.head.pending = saved;
            Ok(())
        }
        Err(e) => Err(e),
    }
}
/// Fire site for compiled/interpreted code: UNDEF when the hook raised.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_trace(th: *mut ThreadHead, ev: u32, fr: *mut Frame, value: Value) -> Value {
    match trace_fire(t(th), ev, fr, value) {
        Ok(()) => Value::NIL,
        Err(_) => Value::UNDEF,
    }
}
/// Coverage is set up, including when counting is temporarily suspended.
pub static COVERAGE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set by the driver for Coverage.line_stub. Returns parser diagnostics
/// on a syntax error without executing the source.
pub static EXEC_LINES_HOOK: std::sync::OnceLock<fn(&[u8], &str) -> Result<Vec<u32>, String>> = std::sync::OnceLock::new();
/// String eval without a filename registers methods but no line or branch
/// events. The synthesized backtrace path need not be unique.
pub static COVERAGE_ANON_EVAL: std::sync::OnceLock<EvalFn> = std::sync::OnceLock::new();
/// `load(path, wrap)` runs in a separate lexical scope but counts as a
/// loaded script even if coverage of eval strings is disabled.
pub static COVERAGE_LOAD: std::sync::OnceLock<fn(&mut Thread, &str, &[u8], Value, Value) -> R> = std::sync::OnceLock::new();
