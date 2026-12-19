//! Method definition (per-arity trampolines), calls into Ruby, blocks,
//! and the protect/rescue/ensure family.
//!
//! A C method is a `MeKind::Builtin` method entry whose `rfn` is the
//! trampoline for its CRuby arity and whose `extra` holds the C function
//! pointer as a Fixnum. `invoke` pushes a frame with `data = me`, which is
//! how the trampoline finds the function (and how `rb_block_given_p`,
//! `rb_call_super` and `rb_yield` find the block / method).
use crate::jmp::{catch, ok, throw};
use crate::*;
use jdruby_runtime::*;
use std::ffi::{c_char, c_int, c_long, c_void};

type F = usize;

/// Keyword flag of the innermost running C method (`rb_keyword_given_p`).
static mut KW: bool = false;

fn cur_fn() -> F {
    let fr = th().head.frame;
    let me = unsafe { (*fr).data };
    rme(me).extra.as_fixnum() as usize
}

/// Objects handed to a C method are never moved (C may keep the VALUE
/// anywhere, e.g. an unmarked static): `GC_NOMOVE`.
#[inline]
fn expose(recv: Value, args: &[Value]) {
    jdruby_gc::pin_permanent(recv);
    for &a in args {
        jdruby_gc::pin_permanent(a);
    }
}

macro_rules! tramp {
    ($name:ident; $($a:ident),*) => {
        fn $name(th: &mut Thread, recv: Value, args: &[Value], _blk: Value) -> R {
            let _ = args;
            let f = cur_fn();
            expose(recv, args);
            let kw = th.take_kw();
            let prev = unsafe { std::mem::replace(&mut KW, kw) };
            let r = catch(|| unsafe {
                let g: unsafe extern "C" fn(Value $(, tramp!(@t $a))*) -> Value = std::mem::transmute(f);
                let mut _i = 0usize;
                $(let $a = args[_i]; _i += 1;)*
                g(recv $(, $a)*)
            });
            unsafe { KW = prev };
            r
        }
    };
    (@t $a:ident) => { Value };
}
tramp!(t0;);
tramp!(t1; a);
tramp!(t2; a, b);
tramp!(t3; a, b, c);
tramp!(t4; a, b, c, d);
tramp!(t5; a, b, c, d, e);
tramp!(t6; a, b, c, d, e, f_);
tramp!(t7; a, b, c, d, e, f_, g_);
tramp!(t8; a, b, c, d, e, f_, g_, h);
tramp!(t9; a, b, c, d, e, f_, g_, h, i);
tramp!(t10; a, b, c, d, e, f_, g_, h, i, j);
tramp!(t11; a, b, c, d, e, f_, g_, h, i, j, k);
tramp!(t12; a, b, c, d, e, f_, g_, h, i, j, k, l);
tramp!(t13; a, b, c, d, e, f_, g_, h, i, j, k, l, m);
tramp!(t14; a, b, c, d, e, f_, g_, h, i, j, k, l, m, n);
tramp!(t15; a, b, c, d, e, f_, g_, h, i, j, k, l, m, n, o);

fn tm1(th: &mut Thread, recv: Value, args: &[Value], _blk: Value) -> R {
    let f = cur_fn();
    expose(recv, args);
    let kw = th.take_kw();
    let prev = unsafe { std::mem::replace(&mut KW, kw) };
    // a private copy: C code may write to argv
    let mut v: Vec<Value> = args.to_vec();
    let r = catch(|| unsafe {
        let g: unsafe extern "C" fn(c_int, *mut Value, Value) -> Value = std::mem::transmute(f);
        g(v.len() as c_int, v.as_mut_ptr(), recv)
    });
    drop(v);
    unsafe { KW = prev };
    r
}
fn tm2(th: &mut Thread, recv: Value, args: &[Value], _blk: Value) -> R {
    let f = cur_fn();
    expose(recv, args);
    let kw = th.take_kw();
    let prev = unsafe { std::mem::replace(&mut KW, kw) };
    let a = ary_from_slice(args);
    let r = catch(|| unsafe {
        let g: unsafe extern "C" fn(Value, Value) -> Value = std::mem::transmute(f);
        g(recv, a)
    });
    unsafe { KW = prev };
    r
}

fn tramp_for(arity: c_int) -> RFn {
    match arity {
        -2 => tm2,
        -1 => tm1,
        0 => t0,
        1 => t1,
        2 => t2,
        3 => t3,
        4 => t4,
        5 => t5,
        6 => t6,
        7 => t7,
        8 => t8,
        9 => t9,
        10 => t10,
        11 => t11,
        12 => t12,
        13 => t13,
        14 => t14,
        15 => t15,
        _ => crate::jmp::raise(vm().c.argument_error, &format!("arity out of range: {arity} for -2..15")),
    }
}

pub(crate) fn not_implemented_message(th: &Thread) -> String {
    let frame = th.head.frame;
    let me = if frame.is_null() { Value::NIL } else { unsafe { (*frame).data } };
    let name = if is_internal(me, INT_ME) { sym_str(rme(me).orig_name) } else { "" };
    format!("{name}() function is unimplemented on this machine")
}

fn not_implemented(th: &mut Thread, _: Value, _: &[Value], _: Value) -> R {
    Err(th.raise(vm().c.not_implemented_error, not_implemented_message(th)))
}

pub fn define(klass: Value, name: &str, func: *const c_void, argc: c_int, visi: Visi) -> Value {
    let rfn = tramp_for(argc);
    // The marker has an extra parameter and must never be called via the
    // arity-specific C trampoline. CRuby installs a variadic method instead.
    if func == crate::object::rb_f_notimplement as *const c_void {
        let s = intern(name);
        let me = me_new(klass, s, MeKind::Builtin, visi);
        rme(me).rfn = Some(not_implemented);
        rme(me).arity = -1;
        rme(me).extra = Value::UNDEF;
        add_method(klass, s, me);
        return me;
    }
    let me = def_visi(klass, name, if argc < 0 { -1 } else { argc }, rfn, visi);
    rme(me).extra = Value::fixnum(func as i64);
    me
}
unsafe fn visi_of_cref(name: &str) -> Visi {
    if name == "initialize" || name == "initialize_copy" || name == "initialize_clone" || name == "initialize_dup" || name == "respond_to_missing?" {
        Visi::Private
    } else {
        Visi::Public
    }
}

#[no_mangle]
pub unsafe extern "C" fn rb_define_method(klass: Value, name: *const c_char, func: *const c_void, argc: c_int) {
    let n = cstr(name);
    define(klass, n, func, argc, visi_of_cref(n));
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_method_id(klass: Value, mid: ID, func: *const c_void, argc: c_int) {
    let n = sym_str(id2sym(mid));
    define(klass, n, func, argc, visi_of_cref(n));
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_private_method(klass: Value, name: *const c_char, func: *const c_void, argc: c_int) {
    define(klass, cstr(name), func, argc, Visi::Private);
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_protected_method(klass: Value, name: *const c_char, func: *const c_void, argc: c_int) {
    define(klass, cstr(name), func, argc, Visi::Protected);
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_singleton_method(obj: Value, name: *const c_char, func: *const c_void, argc: c_int) {
    let sc = ok(singleton_class(th(), obj));
    define(sc, cstr(name), func, argc, Visi::Public);
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_module_function(m: Value, name: *const c_char, func: *const c_void, argc: c_int) {
    define(m, cstr(name), func, argc, Visi::Private);
    rb_define_singleton_method(m, name, func, argc);
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_global_function(name: *const c_char, func: *const c_void, argc: c_int) {
    rb_define_module_function(vm().c.kernel, name, func, argc);
}
#[no_mangle]
pub unsafe extern "C" fn rb_undef_method(klass: Value, name: *const c_char) {
    undef_method(klass, intern(cstr(name)));
}
#[no_mangle]
pub unsafe extern "C" fn rb_undef(klass: Value, id: ID) {
    undef_method(klass, id2sym(id));
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_alias(klass: Value, new: *const c_char, old: *const c_char) {
    ok(alias_method(th(), klass, intern(cstr(new)), intern(cstr(old))));
}
#[no_mangle]
pub unsafe extern "C" fn rb_alias(klass: Value, new: ID, old: ID) {
    ok(alias_method(th(), klass, id2sym(new), id2sym(old)));
}
#[no_mangle]
pub unsafe extern "C" fn rb_attr(klass: Value, id: ID, read: c_int, write: c_int, _ex: c_int) {
    let name = sym_str(id2sym(id));
    let iv = intern(&format!("@{name}"));
    if read != 0 {
        let me = me_new(klass, id2sym(id), MeKind::AttrReader, Visi::Public);
        rme(me).extra = iv;
        rme(me).arity = 0;
        add_method(klass, id2sym(id), me);
    }
    if write != 0 {
        let s = intern(&format!("{name}="));
        let me = me_new(klass, s, MeKind::AttrWriter, Visi::Public);
        rme(me).extra = iv;
        rme(me).arity = 1;
        add_method(klass, s, me);
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_attr(klass: Value, name: *const c_char, read: c_int, write: c_int) {
    rb_attr(klass, sym2id(intern(cstr(name))), read, write, 0);
}

// ---- allocators ---------------------------------------------------------------
static mut ALLOCS: Vec<(Value, usize)> = Vec::new();
fn c_alloc(th: &mut Thread, cls: Value) -> R {
    let mut c = cls;
    let f = loop {
        if let Some(&(_, f)) = unsafe { ALLOCS.iter().find(|(k, _)| *k == c) } {
            break f;
        }
        c = superclass_of(c);
        if c.is_nil() || !c.is_heap() {
            return Err(th.type_error(format!("allocator undefined for {}", class_name(cls))));
        }
    };
    catch(|| unsafe {
        let g: unsafe extern "C" fn(Value) -> Value = std::mem::transmute(f);
        g(cls)
    })
}
#[no_mangle]
pub unsafe extern "C" fn rb_define_alloc_func(klass: Value, func: *const c_void) {
    ALLOCS.retain(|(k, _)| *k != klass);
    ALLOCS.push((klass, func as usize));
    add_root(klass);
    cdata(klass).alloc = Some(c_alloc);
    // subclasses created before this call copy the allocator at creation
    for &s in cdata(klass).subclasses.clone().iter() {
        let addr = |c: Value| cdata(c).alloc.map(|f| f as usize);
        if cdata(s).alloc.is_none() || addr(s) == addr(vm().c.object) {
            cdata(s).alloc = Some(c_alloc);
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_undef_alloc_func(klass: Value) {
    ALLOCS.retain(|(k, _)| *k != klass);
    cdata(klass).alloc = None;
}
#[no_mangle]
pub unsafe extern "C" fn rb_get_alloc_func(klass: Value) -> *const c_void {
    let mut c = klass;
    while c.is_heap() {
        if let Some(&(_, f)) = ALLOCS.iter().find(|(k, _)| *k == c) {
            return f as *const c_void;
        }
        c = superclass_of(c);
    }
    std::ptr::null()
}

// ---- calls ------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_funcallv(recv: Value, mid: ID, argc: c_int, argv: *const Value) -> Value {
    ok(call(th(), recv, id2sym(mid), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_funcallv_kw(recv: Value, mid: ID, argc: c_int, argv: *const Value, kw: c_int) -> Value {
    ok(call_kw(th(), recv, id2sym(mid), vals(argv, argc), Value::NIL, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_funcallv_public(recv: Value, mid: ID, argc: c_int, argv: *const Value) -> Value {
    ok(call_public(th(), recv, id2sym(mid), vals(argv, argc), Value::NIL, false))
}
#[no_mangle]
pub unsafe extern "C" fn rb_funcallv_public_kw(recv: Value, mid: ID, argc: c_int, argv: *const Value, kw: c_int) -> Value {
    ok(call_public(th(), recv, id2sym(mid), vals(argv, argc), Value::NIL, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_funcall_with_block(recv: Value, mid: ID, argc: c_int, argv: *const Value, blk: Value) -> Value {
    ok(call_public(th(), recv, id2sym(mid), vals(argv, argc), blk, false))
}
#[no_mangle]
pub unsafe extern "C" fn rb_funcall_with_block_kw(recv: Value, mid: ID, argc: c_int, argv: *const Value, blk: Value, kw: c_int) -> Value {
    ok(call_public(th(), recv, id2sym(mid), vals(argv, argc), blk, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_funcall_passing_block(recv: Value, mid: ID, argc: c_int, argv: *const Value) -> Value {
    let blk = frame_block(th().head.frame);
    ok(call_public(th(), recv, id2sym(mid), vals(argv, argc), blk, false))
}
#[no_mangle]
pub unsafe extern "C" fn rb_funcall_passing_block_kw(recv: Value, mid: ID, argc: c_int, argv: *const Value, kw: c_int) -> Value {
    let blk = frame_block(th().head.frame);
    ok(call_public(th(), recv, id2sym(mid), vals(argv, argc), blk, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_apply(recv: Value, mid: ID, args: Value) -> Value {
    let a = ary_ref(args).clone();
    ok(call(th(), recv, id2sym(mid), &a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_funcall(recv: Value, mid: ID, argc: c_int, argv: *const Value) -> Value {
    match ok(call_opt(th(), recv, id2sym(mid), vals(argv, argc))) {
        Some(v) => v,
        None => Value::UNDEF,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_call_super(argc: c_int, argv: *const Value) -> Value {
    let t = th();
    let fr = t.head.frame;
    let blk = frame_block(fr);
    ok(super_call(t, fr, vals(argv, argc), blk, 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_call_super_kw(argc: c_int, argv: *const Value, kw: c_int) -> Value {
    let t = th();
    let fr = t.head.frame;
    let blk = frame_block(fr);
    ok(super_call(t, fr, vals(argv, argc), blk, if kw != 0 { CALL_KWARGS } else { 0 }))
}
#[no_mangle]
pub unsafe extern "C" fn rb_current_receiver() -> Value {
    (*th().head.frame).self_
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_call_init(obj: Value, argc: c_int, argv: *const Value) {
    let blk = frame_block(th().head.frame);
    ok(call_blk(th(), obj, sym::INITIALIZE, vals(argv, argc), blk));
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_call_init_kw(obj: Value, argc: c_int, argv: *const Value, kw: c_int) {
    let blk = frame_block(th().head.frame);
    ok(call_kw(th(), obj, sym::INITIALIZE, vals(argv, argc), blk, kw != 0));
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_new_instance(argc: c_int, argv: *const Value, klass: Value) -> Value {
    ok(new_instance(th(), klass, vals(argv, argc), Value::NIL, false))
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_new_instance_kw(argc: c_int, argv: *const Value, klass: Value, kw: c_int) -> Value {
    ok(new_instance(th(), klass, vals(argv, argc), Value::NIL, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_class_new_instance_pass_kw(argc: c_int, argv: *const Value, klass: Value) -> Value {
    ok(new_instance(th(), klass, vals(argv, argc), Value::NIL, KW))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_alloc(klass: Value) -> Value {
    ok(alloc_instance(th(), klass))
}
#[no_mangle]
pub unsafe extern "C" fn rb_keyword_given_p() -> c_int {
    KW as c_int
}

// ---- blocks ---------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_block_given_p() -> c_int {
    frame_block(th().head.frame).truthy() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_need_block() {
    if rb_block_given_p() == 0 {
        crate::jmp::raise(vm().c.local_jump_error, "no block given");
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_block_proc() -> Value {
    let b = frame_block(th().head.frame);
    if b.is_nil() {
        crate::jmp::raise(vm().c.argument_error, "tried to create Proc object without a block");
    }
    b
}
#[no_mangle]
pub unsafe extern "C" fn rb_block_lambda() -> Value {
    rb_block_proc()
}
fn cur_block() -> Value {
    let b = frame_block(th().head.frame);
    if b.is_nil() {
        crate::jmp::raise(vm().c.local_jump_error, "no block given");
    }
    b
}
#[no_mangle]
pub unsafe extern "C" fn rb_yield(v: Value) -> Value {
    let b = cur_block();
    if v.is_undef() {
        return ok(yield_(th(), b, &[]));
    }
    ok(yield_(th(), b, &[v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_yield_values2(argc: c_int, argv: *const Value) -> Value {
    let b = cur_block();
    ok(yield_(th(), b, vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_yield_values_kw(argc: c_int, argv: *const Value, kw: c_int) -> Value {
    let b = cur_block();
    ok(call_proc_kw(th(), b, vals(argv, argc), Value::NIL, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_yield_splat(args: Value) -> Value {
    let b = cur_block();
    let a = ary_ref(args).clone();
    ok(yield_(th(), b, &a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_yield_block(_y: Value, _cb: Value, argc: c_int, argv: *const Value, blk: Value) -> Value {
    let b = cur_block();
    ok(call_proc(th(), b, vals(argv, argc), blk))
}

/// Native proc backing `rb_block_call`/`rb_proc_new`: extra = [fn, data2].
fn cblock(th: &mut Thread, p: Value, args: &[Value], blk: Value) -> R {
    let e = rproc(p).extra;
    if !is_array(e) {
        return Err(th.raise(vm().c.local_jump_error, "block called after its iteration ended"));
    }
    let f = ary_ref(e)[0].as_fixnum() as usize;
    let d = ary_ref(e)[1];
    let first = args.first().copied().unwrap_or(Value::NIL);
    let argv: Vec<Value> = args.to_vec();
    th.iter_stack.push(p);
    let r = catch(|| unsafe {
        let g: unsafe extern "C" fn(Value, Value, c_int, *const Value, Value) -> Value = std::mem::transmute(f);
        g(first, d, argv.len() as c_int, argv.as_ptr(), blk)
    });
    th.iter_stack.pop();
    r
}
fn make_cblock(func: *const c_void, data2: Value, lambda: bool) -> Value {
    let e = ary_from_slice(&[Value::fixnum(func as i64), data2]);
    native_proc(cblock, e, -1, lambda)
}
#[no_mangle]
pub unsafe extern "C" fn rb_proc_new(func: *const c_void, val: Value) -> Value {
    make_cblock(func, val, false)
}
#[no_mangle]
pub unsafe extern "C" fn rb_func_lambda_new(func: *const c_void, val: Value, _min: c_int, _max: c_int) -> Value {
    make_cblock(func, val, true)
}
fn block_call(obj: Value, mid: Value, args: &[Value], func: *const c_void, data2: Value, kw: bool) -> Value {
    let t = th();
    let blk = if func.is_null() { frame_block(t.head.frame) } else { make_cblock(func, data2, false) };
    let _g = root_scope();
    root(blk);
    let r = call_kw(t, obj, mid, args, blk, kw);
    if !func.is_null() {
        rproc(blk).extra = Value::NIL;
    }
    match r {
        Ok(v) => v,
        Err(_) => {
            if let Some(tg) = pending_throw(t) {
                if tg.kind == THROW_CATCH && tg.tag == blk {
                    let v = tg.val;
                    t.head.pending = Value::NIL;
                    return v;
                }
            }
            throw()
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_block_call(obj: Value, mid: ID, argc: c_int, argv: *const Value, func: *const c_void, data2: Value) -> Value {
    block_call(obj, id2sym(mid), vals(argv, argc), func, data2, false)
}
#[no_mangle]
pub unsafe extern "C" fn rb_block_call_kw(obj: Value, mid: ID, argc: c_int, argv: *const Value, func: *const c_void, data2: Value, kw: c_int) -> Value {
    block_call(obj, id2sym(mid), vals(argv, argc), func, data2, kw != 0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_each(obj: Value) -> Value {
    ok(call(th(), obj, intern("each"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_iterate(it: *const c_void, data1: Value, func: *const c_void, data2: Value) -> Value {
    // obsolete API: it(data1) is called with a block calling func
    let t = th();
    let blk = make_cblock(func, data2, false);
    let fr = t.head.frame;
    let saved = (*fr).blk;
    (*fr).blk = blk;
    let r = catch(|| {
        let g: unsafe extern "C" fn(Value) -> Value = std::mem::transmute(it);
        g(data1)
    });
    (*fr).blk = saved;
    ok(r)
}
#[no_mangle]
pub unsafe extern "C" fn rb_iter_break_value(v: Value) -> ! {
    let _ = iter_break(th(), v);
    throw()
}
#[no_mangle]
pub unsafe extern "C" fn rb_iter_break() -> ! {
    rb_iter_break_value(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_proc_call(p: Value, args: Value) -> Value {
    let a = ary_ref(args).clone();
    ok(call_proc(th(), p, &a, Value::NIL))
}
#[no_mangle]
pub unsafe extern "C" fn rb_proc_call_kw(p: Value, args: Value, kw: c_int) -> Value {
    let a = ary_ref(args).clone();
    ok(call_proc_kw(th(), p, &a, Value::NIL, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_proc_call_with_block(p: Value, argc: c_int, argv: *const Value, blk: Value) -> Value {
    ok(call_proc(th(), p, vals(argv, argc), blk))
}
#[no_mangle]
pub unsafe extern "C" fn rb_proc_call_with_block_kw(p: Value, argc: c_int, argv: *const Value, blk: Value, kw: c_int) -> Value {
    ok(call_proc_kw(th(), p, vals(argv, argc), blk, kw != 0))
}
#[no_mangle]
pub unsafe extern "C" fn rb_proc_arity(p: Value) -> c_int {
    proc_arity(p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_proc_lambda_p(p: Value) -> Value {
    Value::from_bool(rproc(p).lambda)
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_is_proc(p: Value) -> Value {
    Value::from_bool(is_proc(p))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_is_method(p: Value) -> Value {
    Value::from_bool(p.is_heap() && is_kind(p, Kind::Method))
}
#[no_mangle]
pub unsafe extern "C" fn rb_method_call(argc: c_int, argv: *const Value, m: Value) -> Value {
    ok(call(th(), m, sym::CALL, vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_method(obj: Value, name: Value) -> Value {
    ok(call(th(), obj, intern("method"), &[name]))
}

// ---- protect / rescue / ensure ------------------------------------------------------
pub const TAG_RETURN: c_int = 1;
pub const TAG_BREAK: c_int = 2;
pub const TAG_NEXT: c_int = 3;
pub const TAG_RETRY: c_int = 4;
pub const TAG_REDO: c_int = 5;
pub const TAG_RAISE: c_int = 6;
pub const TAG_THROW: c_int = 7;
pub const TAG_FATAL: c_int = 8;

fn take_pending_state() -> c_int {
    let t = th();
    let p = t.head.pending;
    let st = if is_exception(p) {
        t.errinfo = p;
        TAG_RAISE
    } else if let Some(tt) = pending_throw(t) {
        match tt.kind {
            THROW_BREAK => TAG_BREAK,
            THROW_RETURN => TAG_RETURN,
            THROW_NEXT => TAG_NEXT,
            _ => TAG_THROW,
        }
    } else {
        TAG_RAISE
    };
    // Exceptions are already rooted in the current Fiber's errinfo.
    // Internal return/break/throw tokens must survive a GC too, without
    // exposing them as Ruby's $! or retaining another Fiber's value.
    coro_replace_protected_tag(if is_exception(p) { Value::NIL } else { p });
    t.head.pending = Value::NIL;
    st
}

#[no_mangle]
pub unsafe extern "C" fn rb_protect(func: *const c_void, arg: Value, state: *mut c_int) -> Value {
    let r = catch(|| {
        let g: unsafe extern "C" fn(Value) -> Value = std::mem::transmute(func);
        g(arg)
    });
    match r {
        Ok(v) => {
            if !state.is_null() {
                *state = 0;
            }
            v
        }
        Err(_) => {
            let s = take_pending_state();
            if !state.is_null() {
                *state = s;
            }
            Value::NIL
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jump_tag(state: c_int) -> ! {
    let t = th();
    let p = coro_replace_protected_tag(Value::NIL);
    if state == TAG_RAISE && is_exception(t.errinfo) {
        t.head.pending = t.errinfo;
    } else if p.is_nil() || p.is_undef() {
        let _ = raise_value(t, exc_new(vm().c.runtime_error, "unknown jump tag"));
    } else {
        t.head.pending = p;
    }
    throw()
}
#[no_mangle]
pub unsafe extern "C" fn rb_errinfo() -> Value {
    th().errinfo
}
#[no_mangle]
pub unsafe extern "C" fn rb_set_errinfo(e: Value) {
    if !e.is_nil() && !is_exception(e) {
        crate::jmp::raise(vm().c.type_error, "assigning non-exception to $!");
    }
    th().errinfo = e;
    coro_replace_protected_tag(Value::NIL);
}
#[no_mangle]
pub unsafe extern "C" fn rb_ensure(b: *const c_void, d1: Value, e: *const c_void, d2: Value) -> Value {
    let r = catch(|| {
        let g: unsafe extern "C" fn(Value) -> Value = std::mem::transmute(b);
        g(d1)
    });
    let t = th();
    // the ensure clause runs with the pending exit put aside (and $! set)
    let saved = std::mem::replace(&mut t.head.pending, Value::NIL);
    let saved_err = t.errinfo;
    if is_exception(saved) {
        t.errinfo = saved;
    }
    let r2 = catch(|| {
        let g: unsafe extern "C" fn(Value) -> Value = std::mem::transmute(e);
        g(d2)
    });
    if r2.is_err() {
        throw();
    }
    t.errinfo = saved_err;
    match r {
        Ok(v) => v,
        Err(_) => {
            t.head.pending = saved;
            throw()
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rescue(b: *const c_void, d1: Value, rf: *const c_void, d2: Value, classes: *const Value, n: c_int) -> Value {
    let r = catch(|| {
        let g: unsafe extern "C" fn(Value) -> Value = std::mem::transmute(b);
        g(d1)
    });
    match r {
        Ok(v) => v,
        Err(_) => {
            let t = th();
            let p = t.head.pending;
            let cls = vals(classes, n);
            let matches = is_exception(p) && (cls.is_empty() && is_a(p, vm().c.standard_error) || cls.iter().any(|&c| is_a(p, c)));
            if !matches {
                throw();
            }
            t.head.pending = Value::NIL;
            let saved = std::mem::replace(&mut t.errinfo, p);
            let r = if rf.is_null() {
                Ok(Value::NIL)
            } else {
                catch(|| {
                    let g: unsafe extern "C" fn(Value, Value) -> Value = std::mem::transmute(rf);
                    g(d2, p)
                })
            };
            t.errinfo = saved;
            ok(r)
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_rescue(b: *const c_void, d1: Value, rf: *const c_void, d2: Value) -> Value {
    rb_jd_rescue(b, d1, rf, d2, std::ptr::null(), 0)
}

// ---- throw / catch ------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_throw_obj(tag: Value, val: Value) -> ! {
    let _ = call(th(), vm().c.kernel, intern("throw"), &[tag, val]);
    throw()
}
#[no_mangle]
pub unsafe extern "C" fn rb_throw(tag: *const c_char, val: Value) -> ! {
    rb_throw_obj(intern(cstr(tag)), val)
}
fn ccatch(th: &mut Thread, p: Value, args: &[Value], _blk: Value) -> R {
    let e = rproc(p).extra;
    let f = ary_ref(e)[0].as_fixnum() as usize;
    let d = ary_ref(e)[1];
    let tag = args.first().copied().unwrap_or(Value::NIL);
    let _ = th;
    catch(|| unsafe {
        let g: unsafe extern "C" fn(Value, Value, c_int, *const Value, Value) -> Value = std::mem::transmute(f);
        g(tag, d, 0, std::ptr::null(), Value::NIL)
    })
}
#[no_mangle]
pub unsafe extern "C" fn rb_catch_obj(tag: Value, func: *const c_void, data: Value) -> Value {
    let e = ary_from_slice(&[Value::fixnum(func as i64), data]);
    let p = native_proc(ccatch, e, -1, false);
    ok(call_blk(th(), vm().c.kernel, intern("catch"), &[tag], p))
}
#[no_mangle]
pub unsafe extern "C" fn rb_catch(tag: *const c_char, func: *const c_void, data: Value) -> Value {
    rb_catch_obj(intern(cstr(tag)), func, data)
}

// ---- arguments ----------------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_error_arity(argc: c_int, min: c_int, max: c_int) -> ! {
    let _ = raise_argc(th(), argc as usize, min as usize, max as isize);
    throw()
}
/// `rb_scan_args` keyword part: returns the trailing hash of argv if it is
/// a keyword hash for this call (`kw_flag`: RB_SCAN_ARGS_*), else nil.
#[no_mangle]
pub unsafe extern "C" fn rb_jd_scan_kw(argc: c_int, argv: *const Value, kw_flag: c_int) -> Value {
    if argc <= 0 {
        return Value::NIL;
    }
    let last = *argv.add(argc as usize - 1);
    let given = match kw_flag {
        1 => true,  // RB_SCAN_ARGS_KEYWORDS
        3 => is_hash(last), // RB_SCAN_ARGS_LAST_HASH_KEYWORDS
        _ => KW,
    };
    if given && is_hash(last) { last } else { Value::NIL }
}
#[no_mangle]
pub unsafe extern "C" fn rb_get_kwargs(hash: Value, table: *const ID, required: c_int, optional: c_int, values: *mut Value) -> c_int {
    let t = th();
    let rest = optional < 0;
    let optional = if optional < 0 { -1 - optional } else { optional };
    let n = (required + optional) as usize;
    let mut found = 0;
    let h = if hash.is_nil() || hash.is_undef() { Value::NIL } else { hash };
    let mut missing = vec![];
    for i in 0..n {
        let k = id2sym(*table.add(i));
        let v = if h.is_nil() { None } else { ok(hash_get(t, h, k)) };
        match v {
            Some(v) => {
                found += 1;
                if !values.is_null() {
                    *values.add(i) = v;
                }
                if !values.is_null() || !rest {
                    let _ = ok(hash_delete(t, h, k));
                }
            }
            None => {
                if !values.is_null() {
                    *values.add(i) = Value::UNDEF;
                }
                if (i as c_int) < required {
                    missing.push(sym_str(k).to_string());
                }
            }
        }
    }
    if !missing.is_empty() {
        let w = if missing.len() == 1 { "keyword" } else { "keywords" };
        let l: Vec<String> = missing.iter().map(|s| format!(":{s}")).collect();
        crate::jmp::raise(vm().c.argument_error, &format!("missing {w}: {}", l.join(", ")));
    }
    if !rest && !h.is_nil() && hash_len(h) > 0 {
        let ks: Vec<String> = hash_pairs(h).iter().map(|(k, _)| inspect_str(t, *k).unwrap_or_default()).collect();
        let w = if ks.len() == 1 { "keyword" } else { "keywords" };
        crate::jmp::raise(vm().c.argument_error, &format!("unknown {w}: {}", ks.join(", ")));
    }
    found
}
#[no_mangle]
pub unsafe extern "C" fn rb_extract_keywords(orighash: *mut Value) -> Value {
    let h = *orighash;
    if !is_hash(h) || hash_len(h) == 0 {
        *orighash = Value::NIL;
        return Value::NIL;
    }
    let mut kw = vec![];
    let mut other = vec![];
    for (k, v) in hash_pairs(h) {
        if k.is_static_sym() { kw.push((k, v)) } else { other.push((k, v)) }
    }
    *orighash = if other.is_empty() { Value::NIL } else { ok(hash_from_pairs(th(), &other)) };
    if kw.is_empty() { Value::NIL } else { ok(hash_from_pairs(th(), &kw)) }
}

// ---- eval / require -----------------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_eval_string(src: *const c_char) -> Value {
    let t = th();
    match vm().hooks.eval {
        Some(f) => ok(f(t, cbytes(src), "(eval)", 1, vm().main_obj, Value::NIL)),
        None => crate::jmp::raise(vm().c.not_implemented_error, "eval is not available"),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_eval_string_protect(src: *const c_char, state: *mut c_int) -> Value {
    unsafe extern "C" fn body(s: Value) -> Value {
        rb_eval_string(s.0 as *const c_char)
    }
    rb_protect(body as *const c_void, Value(src as u64), state)
}
#[no_mangle]
pub unsafe extern "C" fn rb_require(name: *const c_char) -> Value {
    Value::from_bool(ok(require(th(), cstr(name))))
}
#[no_mangle]
pub unsafe extern "C" fn rb_require_string(name: Value) -> Value {
    Value::from_bool(ok(require(th(), &str_lossy(name))))
}
#[no_mangle]
pub unsafe extern "C" fn rb_f_require(_self: Value, name: Value) -> Value {
    rb_require_string(name)
}
#[no_mangle]
pub unsafe extern "C" fn rb_provide(name: *const c_char) {
    let f = gvar_raw("$LOADED_FEATURES");
    if is_array(f) {
        ary_push(f, str_from(format!("{}.rb", cstr(name))));
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_provided(name: *const c_char) -> c_int {
    let n = cstr(name);
    let f = gvar_raw("$LOADED_FEATURES");
    let hit = is_array(f)
        && ary_ref(f).iter().any(|&x| {
            is_string(x) && {
                let s = str_lossy(x);
                s.ends_with(&format!("/{n}.rb")) || s.ends_with(&format!("/{n}.so")) || s == format!("{n}.rb")
            }
        });
    hit as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_feature_provided(name: *const c_char, _loading: *mut *const c_char) -> c_int {
    rb_provided(name)
}
#[no_mangle]
pub unsafe extern "C" fn rb_obj_instance_eval(argc: c_int, argv: *const Value, obj: Value) -> Value {
    let blk = frame_block(th().head.frame);
    ok(call_blk(th(), obj, intern("instance_eval"), vals(argv, argc), blk))
}
#[no_mangle]
pub unsafe extern "C" fn rb_mod_module_eval(argc: c_int, argv: *const Value, m: Value) -> Value {
    let blk = frame_block(th().head.frame);
    ok(call_blk(th(), m, intern("module_eval"), vals(argv, argc), blk))
}
#[no_mangle]
pub unsafe extern "C" fn rb_frame_this_func() -> ID {
    let me = (*th().head.frame).data;
    if is_internal(me, INT_ME) { sym2id(rme(me).name) } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn rb_frame_callee() -> ID {
    rb_frame_this_func()
}
#[no_mangle]
pub unsafe extern "C" fn rb_sourcefile() -> *const c_char {
    let (f, _) = current_location(th());
    leak_cstr(f)
}
#[no_mangle]
pub unsafe extern "C" fn rb_sourceline() -> c_int {
    current_location(th()).1 as c_int
}
pub fn leak_cstr(s: String) -> *const c_char {
    std::ffi::CString::new(s).unwrap_or_default().into_raw()
}
#[no_mangle]
pub unsafe extern "C" fn rb_set_end_proc(func: *const c_void, data: Value) {
    let p = make_cblock(func, data, false);
    // at_exit { func(data) }: the block function receives (nil, data)
    let _ = call_blk(th(), vm().c.kernel, intern("at_exit"), &[], p);
    add_root(p);
}
#[no_mangle]
pub unsafe extern "C" fn rb_exec_recursive(func: *const c_void, obj: Value, arg: Value) -> Value {
    static mut ACTIVE: Vec<(usize, Value)> = Vec::new();
    let key = (func as usize, obj);
    let rec = ACTIVE.contains(&key);
    if !rec {
        ACTIVE.push(key);
    }
    let r = catch(|| {
        let g: unsafe extern "C" fn(Value, Value, c_int) -> Value = std::mem::transmute(func);
        g(obj, arg, rec as c_int)
    });
    if !rec {
        ACTIVE.retain(|k| *k != key);
    }
    ok(r)
}
#[no_mangle]
pub unsafe extern "C" fn rb_exec_recursive_paired(func: *const c_void, obj: Value, _paired: Value, arg: Value) -> Value {
    rb_exec_recursive(func, obj, arg)
}
#[allow(dead_code)]
fn _unused(_: c_long) {}
