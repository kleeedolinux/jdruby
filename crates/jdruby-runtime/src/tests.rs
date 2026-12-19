use crate::*;

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn every_rt_fn_is_exported() {
    let syms = rt_symbols();
    for f in RT_FNS {
        assert!(syms.iter().any(|(n, a)| *n == f.name && *a != 0), "missing runtime entry point {}", f.name);
    }
    assert_eq!(syms.len(), RT_FNS.len(), "rt_symbols has entries not in RT_FNS");
}

fn ret_arg0(_th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    Ok(a[0])
}

#[test]
fn boot_dispatch_and_mro() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    let c = vm().c.clone_basic();
    assert_eq!(class_name(c.0), "Object");
    let m = define_module("RtTestM");
    let k = define_class("RtTestK", vm().c.object);
    def(m, "echo", 1, ret_arg0);
    include_module(th, k, m).unwrap();
    let anc = ancestors(k);
    assert_eq!(anc[0], k);
    assert_eq!(anc[1], m);
    assert_eq!(anc[2], vm().c.object);
    assert_eq!(anc[3], vm().c.kernel);
    let o = new_object(k);
    let mut cc = CallCache { words: [0; 4] };
    let one = Value::fixnum(1);
    let r = unsafe { jd_rt_send(th.head_ptr(), o, intern("echo"), 1, &one, Value::NIL, 0, &mut cc) };
    assert_eq!(r, one);
    assert_eq!(cc.words[0], k.0);
    // arity error
    let r = unsafe { jd_rt_send(th.head_ptr(), o, intern("echo"), 0, std::ptr::null(), Value::NIL, 0, &mut cc) };
    assert!(r.is_undef());
    let e = th.clear_pending();
    assert!(is_a(e, vm().c.argument_error));
    assert_eq!(str_lossy(ivar_get(e, sym::IV_MESG)), "wrong number of arguments (given 0, expected 1)");
    // prepend goes before the class
    let p = define_module("RtTestP");
    prepend_module(th, k, p).unwrap();
    assert_eq!(ancestors(k)[0], p);
    // singleton classes of classes inherit
    let sc = singleton_class_of(k).unwrap();
    assert_eq!(class_name(sc), "#<Class:RtTestK>");
    assert_eq!(cdata(sc).superclass, singleton_class_of(vm().c.object).unwrap());
    // ivars
    ivar_set(th, o, intern("@a"), one).unwrap();
    assert_eq!(ivar_get(o, intern("@a")), one);
    let mut sc2 = SlotCache { words: [0; 2] };
    assert_eq!(unsafe { jd_rt_ivar_get(th.head_ptr(), o, intern("@a"), &mut sc2) }, one);
    assert_eq!(unsafe { jd_rt_ivar_get(th.head_ptr(), o, intern("@a"), &mut sc2) }, one);
}

impl Classes {
    fn clone_basic(&self) -> (Value,) {
        (self.object,)
    }
}

static NAMES: [u64; 1] = [0];

#[test]
fn bind_args_semantics() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    let b = intern("b").0;
    let kwn: &'static [u64] = Box::leak(Box::new([b]));
    let _ = NAMES;
    // def m(a, o = 1, *r, p, b:, **kw)
    let meta = FuncMeta {
        name: StrRef { ptr: b"m".as_ptr(), len: 1 },
        file: Box::leak(Box::new(StrRef { ptr: b"t.rb".as_ptr(), len: 4 })),
        line: 1,
        kind: FuncKind::Method,
        params: ParamSpec { req: 1, opt: 1, post: 1, rest_slot: 2, kw_names: kwn.as_ptr(), kw_count: 1, kw_required: 1, kwrest_slot: 5, block_slot: 6, flags: 0 },
        env_slots: 0,
        env_names: std::ptr::null(),
        flags: 0,
        param_names: std::ptr::null(),
        parent: std::ptr::null(),
    };
    let mut locals = [Value::NIL; 7];
    let h = hash_new();
    hash_set(th, h, intern("b"), Value::fixnum(9)).unwrap();
    hash_set(th, h, intern("z"), Value::fixnum(8)).unwrap();
    let args = [Value::fixnum(1), Value::fixnum(2), Value::fixnum(3), Value::fixnum(4), h];
    bind_args(th, std::ptr::null_mut(), &meta, &args, true, locals.as_mut_ptr()).unwrap();
    assert_eq!(locals[0], Value::fixnum(1));
    assert_eq!(locals[1], Value::fixnum(2));
    assert_eq!(ary(locals[2]).as_slice(), &[Value::fixnum(3)]);
    assert_eq!(locals[3], Value::fixnum(4));
    assert_eq!(locals[4], Value::fixnum(9));
    assert_eq!(hash_len(locals[5]), 1);
    // too few
    let r = bind_args(th, std::ptr::null_mut(), &meta, &args[..1], false, locals.as_mut_ptr());
    assert!(r.is_err());
    let e = th.clear_pending();
    assert_eq!(str_lossy(ivar_get(e, sym::IV_MESG)), "wrong number of arguments (given 1, expected 2+; required keyword: b)");
    // missing keyword
    let r = bind_args(th, std::ptr::null_mut(), &meta, &args[..2], false, locals.as_mut_ptr());
    assert!(r.is_err());
    let e = th.clear_pending();
    assert_eq!(str_lossy(ivar_get(e, sym::IV_MESG)), "missing keyword: :b");
    // optional left UNDEF
    let h2 = hash_new();
    hash_set(th, h2, intern("b"), Value::fixnum(9)).unwrap();
    bind_args(th, std::ptr::null_mut(), &meta, &[Value::fixnum(1), Value::fixnum(4), h2], true, locals.as_mut_ptr()).unwrap();
    assert!(locals[1].is_undef());
    assert_eq!(locals[3], Value::fixnum(4));
    assert_eq!(ary(locals[2]).len(), 0);
}

#[test]
fn float_formatting() {
    for (f, s) in [(1e20, "1.0e+20"), (1e16, "1.0e+16"), (1e15, "1.0e+15"), (1e14, "100000000000000.0"), (0.0001, "0.0001"), (0.00001, "1.0e-05"), (1.0 / 3.0, "0.3333333333333333"), (100.0, "100.0"), (-0.0, "-0.0"), (2.5e-10, "2.5e-10"), (1.5, "1.5"), (123456.789, "123456.789")] {
        assert_eq!(float_to_s(f), s);
    }
}

#[test]
fn int_arith_promotes() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    let a = Value::fixnum(FIXNUM_MAX);
    let r = int_binop(th, IntOp::Add, a, Value::fixnum(1)).unwrap();
    assert!(is_bignum(r));
    assert_eq!(int_to_s(r, 10), (FIXNUM_MAX as i128 + 1).to_string());
    let back = int_binop(th, IntOp::Sub, r, Value::fixnum(1)).unwrap();
    assert_eq!(back, a);
    assert_eq!(int_binop(th, IntOp::Div, Value::fixnum(7), Value::fixnum(-2)).unwrap(), Value::fixnum(-4));
    assert_eq!(int_binop(th, IntOp::Mod, Value::fixnum(7), Value::fixnum(-2)).unwrap(), Value::fixnum(-1));
    assert_eq!(int_binop(th, IntOp::Mod, Value::fixnum(-7), Value::fixnum(2)).unwrap(), Value::fixnum(1));
}

#[test]
fn ivars_inline_and_spill() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    let k = define_class("RtTestIv", vm().c.object);
    let o = new_object(k);
    assert_eq!(obj_inline_cap(o), OBJ_FIRST_SLOTS);
    let names: Vec<Value> = (0..40).map(|i| intern(&format!("@v{i}"))).collect();
    for (i, n) in names.iter().enumerate() {
        ivar_set(th, o, *n, Value::fixnum(i as i64)).unwrap();
    }
    for (i, n) in names.iter().enumerate() {
        assert_eq!(ivar_get(o, *n), Value::fixnum(i as i64));
    }
    assert_eq!(ivar_list(o).len(), 40);
    assert_eq!(ivar_remove(o, names[1]), Some(Value::fixnum(1)));
    assert!(!ivar_defined(o, names[1]));
    assert_eq!(ivar_list(o).len(), 39);
    // later instances get inline slots for every known ivar
    let o2 = new_object(k);
    assert_eq!(obj_inline_cap(o2), 32);
    ivar_copy(o2, o);
    assert_eq!(ivar_get(o2, names[39]), Value::fixnum(39));
    let mut sc = SlotCache { words: [0; 2] };
    let v = str_from("x");
    unsafe { jd_rt_ivar_set(th.head_ptr(), o2, names[5], v, &mut sc) };
    assert_eq!(sc.words, [k.0, 6]);
    assert_eq!(unsafe { *obj_slots(o2).add(5) }, v);
    jdruby_gc::collect(true);
    assert_eq!(str_lossy(ivar_get(o2, names[5])), "x");
}

#[test]
fn eval_keeps_the_lexical_slots_without_pinning_the_binding() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    let _roots = root_scope();
    let caller = root(binding_of_frame(std::ptr::null_mut()));
    let outer = intern("outside_eval");
    binding_local_set(caller, outer, str_from("retained"));
    let env = binding_payload(caller).unwrap().env;
    let meta = binding_payload(caller).unwrap().meta;
    let data = root(eval_data(th, env, vm().main_obj, vm().top_cref));
    binding_svar_home(th, caller, data);
    assert_eq!(rproc(data).extra, caller);
    binding_finish_eval(data, caller, Value::NIL, std::ptr::null());
    let later = intern("added_later");
    binding_local_set(caller, later, str_from("private"));
    jdruby_gc::collect(true);
    assert!(rproc(data).extra.is_nil());
    let saved = root(binding_new(vm().main_obj, rproc(data).env, meta, vm().top_cref));
    assert_eq!(str_lossy(binding_local_get(saved, outer).unwrap()), "retained");
    assert_eq!(binding_local_get(saved, later), None);
}

/// Array/String storage in the GC heap: growth, inline->buffer transition,
/// large buffers, ownership after old buffers die, under GC stress.
#[test]
fn gc_buffers_growth_and_stress() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _th = init(vec![]);
    jdruby_gc::init(jdruby_gc::Config { stress: true, ..jdruby_gc::Config::default() });
    let keep = ary_new(vec![]);
    assert!(rary(keep).v.is_inline());
    for i in 0..3000i64 {
        let s = str_from(format!("s{i}"));
        ary_push(keep, s);
        if i % 7 == 0 {
            // churn: garbage arrays and strings with buffers
            let g = ary_from_slice(&[Value::fixnum(i); 40]);
            ary_push(g, str_from("x".repeat(100)));
        }
    }
    assert!(!rary(keep).v.is_inline());
    jdruby_gc::collect(true);
    for i in 0..3000i64 {
        let s = ary_ref(keep)[i as usize];
        assert!(is_string(s));
        assert_eq!(&rstr(s).s[..], format!("s{i}").as_bytes());
    }
    // large buffer (> LARGE_MIN) and string doubling
    let big = str_new(b"");
    for _ in 0..20000 {
        rstr(big).s.extend_from_slice(b"ab");
    }
    jdruby_gc::collect(true);
    assert_eq!(rstr(big).s.len(), 40000);
    assert!(rstr(big).s.iter().enumerate().all(|(i, &c)| c == if i % 2 == 0 { b'a' } else { b'b' }));
    // Vec-like API
    let a = ary_from_slice(&[Value::fixnum(1), Value::fixnum(2), Value::fixnum(3)]);
    ary(a).insert(0, Value::fixnum(0));
    assert_eq!(ary(a).remove(1), Value::fixnum(1));
    let d: Vec<Value> = ary(a).drain(0..1).collect();
    assert_eq!(d, vec![Value::fixnum(0)]);
    assert_eq!(ary(a).clone(), vec![Value::fixnum(2), Value::fixnum(3)]);
    ary(a).splice(1..2, vec![Value::fixnum(7); 10]);
    assert_eq!(ary(a).len(), 11);
    ary(a).retain(|x| *x != Value::fixnum(7));
    assert_eq!(ary(a).len(), 1);
    ary_replace(a, (0..100).map(Value::fixnum).collect());
    jdruby_gc::collect(false);
    assert_eq!(ary_ref(a)[99], Value::fixnum(99));
    // regression: growing splice/set_slice (Array#unshift) must keep the
    // existing heap elements traced while the new buffer is allocated
    let q = ary_new(vec![]);
    for i in 0..200i64 {
        let s = str_from(format!("q{i}"));
        ary(q).splice(0..0, [s]);
        wb(q, s);
    }
    jdruby_gc::collect(true);
    for i in 0..200usize {
        assert_eq!(&rstr(ary_ref(q)[i]).s[..], format!("q{}", 199 - i).as_bytes());
    }
    jdruby_gc::init(jdruby_gc::Config::default());
}

fn gen_body(th: &mut Thread, data: Value, arg: Value) -> R {
    // yields data, data+1, ... while allocating; returns the last resume arg
    let mut i = data.as_fixnum();
    let mut last = arg;
    let keep = ary_new(vec![]);
    for _ in 0..50 {
        ary_push(keep, str_from(format!("v{i}")));
        last = coro_yield(th, Value::fixnum(i))?;
        i += 1;
    }
    assert_eq!(ary_ref(keep).len(), 50);
    assert_eq!(&rstr(ary_ref(keep)[49]).s[..], format!("v{}", data.as_fixnum() + 49).as_bytes());
    Ok(last)
}

/// Regression (Bundler heap confusion in `rails new`, Enumerable#flat_map):
/// a builtin copies a dead temporary Array's elements into a Rust Vec and
/// allocates; the copy must keep the elements alive.
#[test]
fn builtin_snapshot_of_dead_array_is_rooted() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    jdruby_gc::init(jdruby_gc::Config::default());
    th.rooting = false;
    th.temps.clear();
    // fresh elements referenced only by `x` (as if made by compiled code),
    // `x` itself only in Rust heap memory the collector does not scan
    let holder: Box<std::cell::Cell<Value>> = Box::new(std::cell::Cell::new(Value::NIL));
    {
        let x = ary_new(vec![]);
        for i in 0..12 {
            ary_push(x, str_from(format!("elem{i}")));
        }
        holder.set(x);
    }
    let snap = in_rust(th, |_th| {
        let v = ary(holder.get()).clone();
        holder.set(Value::NIL);
        for k in 0..3 {
            jdruby_gc::collect(k == 1);
            for i in 0..3000 {
                let _junk = str_from(format!("junk{i}"));
            }
        }
        v.iter().map(|&s| if !jdruby_gc::is_heap_object(s.0) { "<freed>".into() } else if is_string(s) { String::from_utf8_lossy(&rstr(s).s[..]).into_owned() } else { "<not a String>".into() }).collect::<Vec<_>>()
    });
    for (i, s) in snap.iter().enumerate() {
        assert_eq!(s, &format!("elem{i}"));
    }
}

/// Same for the other snapshot forms (rt11 rooting audit): `to_vec` (the
/// slice method used to bypass the rooted `clone`) and `hash_pairs` of a
/// Hash that is cleared while the builtin walks the snapshot.
#[test]
fn builtin_to_vec_and_hash_pairs_snapshots_are_rooted() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    jdruby_gc::init(jdruby_gc::Config::default());
    th.rooting = false;
    th.temps.clear();
    let holder: Box<std::cell::Cell<Value>> = Box::new(std::cell::Cell::new(Value::NIL));
    let hholder: Box<std::cell::Cell<Value>> = Box::new(std::cell::Cell::new(Value::NIL));
    {
        let x = ary_new(vec![]);
        let h = hash_new();
        for i in 0..12 {
            ary_push(x, str_from(format!("elem{i}")));
            let (k, v) = (str_from(format!("key{i}")), str_from(format!("val{i}")));
            hash_set(th, h, k, v).unwrap();
        }
        holder.set(x);
        hholder.set(h);
    }
    let name = |s: Value| if !jdruby_gc::is_heap_object(s.0) { "<freed>".into() } else if is_string(s) { String::from_utf8_lossy(&rstr(s).s[..]).into_owned() } else { "<not a String>".to_string() };
    let (snap, pairs) = in_rust(th, |_th| {
        let v = ary(holder.get()).to_vec();
        ary(holder.get()).clear();
        holder.set(Value::NIL);
        let p = hash_pairs(hholder.get());
        hash_clear(hholder.get());
        hholder.set(Value::NIL);
        for k in 0..3 {
            jdruby_gc::collect(k == 1);
            for i in 0..3000 {
                let _junk = str_from(format!("junk{i}"));
            }
        }
        (v.iter().map(|&s| name(s)).collect::<Vec<_>>(), p.iter().map(|&(k, v)| (name(k), name(v))).collect::<Vec<_>>())
    });
    for (i, s) in snap.iter().enumerate() {
        assert_eq!(s, &format!("elem{i}"));
    }
    for (i, (k, v)) in pairs.iter().enumerate() {
        assert_eq!((k.as_str(), v.as_str()), (format!("key{i}").as_str(), format!("val{i}").as_str()));
    }
}

/// `heap_objects` (ObjectSpace.each_object): finds live objects by class,
/// skips dead ones after a collection, and roots what it returns.
#[test]
fn heap_objects_walk() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    jdruby_gc::init(jdruby_gc::Config::default());
    let marker = |s: Value, p: &str| is_string(s) && String::from_utf8_lossy(&rstr(s).s[..]).starts_with(p);
    let keep = ary_new(vec![]);
    for i in 0..50 {
        ary_push(keep, str_from(format!("hwlive{i}")));
    }
    in_rust(th, |_th| {
        let _s = root_scope();
        for i in 0..2000 {
            let _ = str_from(format!("hwdead{i}"));
        }
        th_clear_temps();
    });
    jdruby_gc::collect(true);
    let _s = root_scope();
    let live = heap_objects(|v| marker(v, "hwlive"));
    assert_eq!(live.len(), 50);
    let dead = heap_objects(|v| marker(v, "hwdead"));
    assert!(dead.len() < 2000, "dead strings still listed: {}", dead.len());
    // the snapshot is rooted: allocation and collection keep it valid
    for k in 0..2 {
        for i in 0..3000 {
            let _ = str_from(format!("junk{i}"));
        }
        jdruby_gc::collect(k == 1);
    }
    assert!(live.iter().all(|&v| marker(v, "hwlive")));
    std::hint::black_box(keep);
}
fn th_clear_temps() {
    let th = crate::vm::main_thread();
    th.temps.clear();
}

static mut HELD: Vec<Value> = Vec::new();
fn temps_body(th: &mut Thread, _d: Value, _a: Value) -> R {
    // a builtin that keeps fresh Values only in Rust heap memory (rooted by
    // the temps net), suspended in the middle
    in_rust(th, |th| {
        for i in 0..300 {
            let s = str_from(format!("held{i}"));
            unsafe { (*(&raw mut HELD)).push(s) };
        }
        coro_yield(th, Value::NIL)?;
        for (i, &s) in unsafe { (*(&raw const HELD)).iter() }.enumerate() {
            assert!(is_string(s), "held {i} is no longer a String");
            assert_eq!(&rstr(s).s[..], format!("held{i}").as_bytes());
        }
        Ok(Value::TRUE)
    })
}

/// Regression (rails new / Bundler heap confusion): the resumer's builtin
/// returning used to truncate the temps net shared with the suspended
/// coroutine, so the coroutine's Values were collected and reused.
#[test]
fn suspended_coroutine_keeps_builtin_temps() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    jdruby_gc::init(jdruby_gc::Config::default());
    th.rooting = false;
    th.temps.clear();
    unsafe { (*(&raw mut HELD)).clear() };
    let c = coro_new(vm().c.object, temps_body, Value::NIL);
    let _s = root_scope();
    root(c);
    // resumed from inside a builtin, which truncates its temps on return
    in_rust(th, |th| coro_resume(th, c, Value::NIL)).unwrap();
    for k in 0..4 {
        jdruby_gc::collect(k % 2 == 0);
        for i in 0..3000 {
            let _junk = str_from(format!("junk{i}"));
        }
    }
    th.rooting = false;
    th.temps.clear();
    assert_eq!(in_rust(th, |th| coro_resume(th, c, Value::NIL)).unwrap(), Value::TRUE);
    unsafe { (*(&raw mut HELD)).clear() };
}

#[test]
fn coroutines_switch_and_gc() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    jdruby_gc::init(jdruby_gc::Config { stress: true, ..jdruby_gc::Config::default() });
    let a = coro_new(vm().c.object, gen_body, Value::fixnum(10));
    let b = coro_new(vm().c.object, gen_body, Value::fixnum(1000));
    for k in 0..50i64 {
        assert_eq!(coro_resume(th, a, Value::NIL).unwrap(), Value::fixnum(10 + k));
        assert_eq!(coro_resume(th, b, Value::NIL).unwrap(), Value::fixnum(1000 + k));
        jdruby_gc::collect(k % 3 == 0);
    }
    assert!(coro_alive(a));
    assert_eq!(coro_resume(th, a, Value::fixnum(77)).unwrap(), Value::fixnum(77));
    assert!(!coro_alive(a));
    assert!(coro_resume(th, a, Value::NIL).is_err());
    th.head.pending = Value::NIL;
    assert!(coro_yield(th, Value::NIL).is_err());
    th.head.pending = Value::NIL;
    // abandoned suspended coroutines are collectable (no builtin temps here)
    th.rooting = false;
    th.temps.clear();
    let fin0 = jdruby_gc::stats().finalized_objects;
    for _ in 0..200 {
        let c = coro_new(vm().c.object, gen_body, Value::fixnum(0));
        coro_resume(th, c, Value::NIL).unwrap();
    }
    jdruby_gc::collect(true);
    jdruby_gc::collect(true);
    let s = jdruby_gc::stats();
    assert!(s.finalized_objects - fin0 > 100, "suspended coroutines not collected: {}", s.finalized_objects - fin0);
    jdruby_gc::init(jdruby_gc::Config::default());
}

static mut QUEUE: Vec<i64> = Vec::new();
fn consumer(th: &mut Thread, _d: Value, _a: Value) -> R {
    let mut sum = 0;
    for _ in 0..100 {
        sched_wait(th, &mut || unsafe { !(*(&raw const QUEUE)).is_empty() }, None)?;
        sum += unsafe { (*(&raw mut QUEUE)).remove(0) };
        let _garbage = str_from("x".repeat(50));
    }
    Ok(Value::fixnum(sum))
}
fn producer(th: &mut Thread, _d: Value, _a: Value) -> R {
    for i in 0..100 {
        unsafe { (*(&raw mut QUEUE)).push(i) };
        if i % 10 == 0 {
            sched_pass(th)?;
        }
    }
    sched_sleep(th, std::time::Duration::from_millis(5))?;
    Ok(Value::fixnum(1))
}
fn raiser(th: &mut Thread, _d: Value, _a: Value) -> R {
    sched_pass(th)?;
    Err(th.runtime_error("boom"))
}
fn waits_forever(th: &mut Thread, _d: Value, _a: Value) -> R {
    sched_wait(th, &mut || false, None)?;
    Ok(Value::NIL)
}

#[test]
fn green_threads() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let th = init(vec![]);
    jdruby_gc::init(jdruby_gc::Config { stress: true, ..jdruby_gc::Config::default() });
    let c = sched_spawn(vm().c.object, consumer, Value::NIL);
    let p = sched_spawn(vm().c.object, producer, Value::NIL);
    assert_eq!(sched_join(th, c, None).unwrap(), Some(Value::fixnum(4950)));
    assert_eq!(sched_join(th, p, None).unwrap(), Some(Value::fixnum(1)));
    assert!(!sched_alive(c));
    let r = sched_spawn(vm().c.object, raiser, Value::NIL);
    assert!(sched_join(th, r, None).is_err());
    th.head.pending = Value::NIL;
    let w = sched_spawn(vm().c.object, waits_forever, Value::NIL);
    let t = std::time::Instant::now() + std::time::Duration::from_millis(20);
    assert_eq!(sched_join(th, w, Some(t)).unwrap(), None);
    assert!(sched_join(th, w, None).is_err(), "deadlock must raise");
    th.head.pending = Value::NIL;
    jdruby_gc::init(jdruby_gc::Config::default());
}

/// Layout promised to codegen (cg4: ME_META_OFFSET in jdruby-abi meta.rs).
#[test]
fn rme_meta_offset() {
    assert_eq!(std::mem::offset_of!(RMe, meta_raw), jdruby_abi::ME_META_OFFSET);
    assert_eq!(std::mem::offset_of!(RMe, func), jdruby_abi::ME_FUNC_OFFSET);
}
