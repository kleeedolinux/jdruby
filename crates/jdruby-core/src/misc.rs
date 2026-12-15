//! Math, Process, Time, ObjectSpace, GC, ENV, ARGV, Set, global constants and variables.
use crate::util::*;
use jdruby_runtime::*;

// ---- Math -----------------------------------------------------------------------------
fn mf(th: &mut Thread, a: &[Value], i: usize) -> R<f64> {
    let v = arg(a, i);
    if is_string(v) || v.is_nil() {
        let d = if v.is_nil() { "nil".to_string() } else { "String".to_string() };
        return Err(th.type_error(format!("can't convert {} into Float", d)));
    }
    expect_f64(th, v)
}
fn domain(th: &mut Thread, name: &str) -> Exc {
    let c = const_get_own(vm().c.math, intern("DomainError")).unwrap();
    th.raise(c, format!("Numerical argument is out of domain - \"{}\"", name))
}

// ---- Process ----------------------------------------------------------------------------
thread_local! { static LAST_STATUS: std::cell::Cell<i64> = const { std::cell::Cell::new(0) }; }
pub fn set_last_status(s: i64) {
    LAST_STATUS.with(|c| c.set(s));
}
fn clock_gettime(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let id = expect_int(th, a[0])?;
    let unit = if a.len() > 1 { sym_str(a[1]).to_string() } else { "float_second".into() };
    let t = if id == 0 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
    } else {
        let mut ts = libc_timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { clock_gettime_sys(if id == 2 || id == 3 { id as i32 } else { 1 }, &mut ts) };
        std::time::Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
    };
    Ok(match unit.as_str() {
        "nanosecond" => fix(t.as_nanos() as i64),
        "microsecond" => fix(t.as_micros() as i64),
        "millisecond" => fix(t.as_millis() as i64),
        "second" => fix(t.as_secs() as i64),
        "float_millisecond" => float_new(t.as_secs_f64() * 1e3),
        "float_microsecond" => float_new(t.as_secs_f64() * 1e6),
        _ => float_new(t.as_secs_f64()),
    })
}
#[repr(C)]
struct libc_timespec {
    tv_sec: i64,
    tv_nsec: i64,
}
extern "C" {
    #[link_name = "clock_gettime"]
    fn clock_gettime_sys(id: i32, ts: *mut libc_timespec) -> i32;
}

pub use crate::time::{time_at, time_at_ns};

// ---- Set (core in Ruby 4.0) -----------------------------------------------------------
fn set_h(s: Value) -> Value {
    let h = ivar_get(s, intern("__h"));
    if is_hash(h) {
        return h;
    }
    let h = hash_new();
    ivar_set_raw(s, intern("__h"), h);
    h
}
pub fn set_from(th: &mut Thread, v: &[Value]) -> R {
    let s = new_object(vm().c.set);
    let h = set_h(s);
    for &x in v {
        hash_set(th, h, x, Value::TRUE)?;
    }
    Ok(s)
}
fn set_items(s: Value) -> Vec<Value> {
    hash_pairs(set_h(s)).into_iter().map(|p| p.0).collect()
}
fn set_filter(th: &mut Thread, s: Value, b: Value, keep: bool, bang: bool) -> R {
    if b.is_nil() {
        return crate::util::enum_for(th, s, if keep { "select!" } else { "reject!" }, &[]);
    }
    check_frozen(th, s)?;
    let items = ary_collect(set_items(s).into_iter());
    let h = set_h(s);
    let mut changed = false;
    for x in ary_ref(items).clone() {
        let r = yield1(th, b, x)?.truthy();
        if r != keep {
            hash_delete(th, h, x)?;
            changed = true;
        }
    }
    Ok(if bang && !changed { Value::NIL } else { s })
}
fn set_arg_items(th: &mut Thread, v: Value) -> R<Vec<Value>> {
    if is_kind(v, Kind::Object) && is_a(v, vm().c.set) {
        return Ok(set_items(v));
    }
    crate::enumerable::to_vec(th, v)
}

// ---- GC module surface (CRuby gc.c / gc.rb names over jdruby_gc's counters) -------------
mod gcs {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    pub static DISABLED: AtomicBool = AtomicBool::new(false);
    pub static MEASURE: AtomicBool = AtomicBool::new(true);
    pub static AUTO_COMPACT: AtomicBool = AtomicBool::new(false);
    pub static PROFILER: AtomicBool = AtomicBool::new(false);
    pub fn get(b: &AtomicBool) -> bool {
        b.load(Relaxed)
    }
    pub fn set(b: &AtomicBool, v: bool) -> bool {
        b.swap(v, Relaxed)
    }
}
/// GC.stat keys (all Integer, like rb_gc_stat's size_t values).
fn gc_stat_pairs() -> Vec<(&'static str, i64)> {
    let st = jdruby_gc::stats();
    let ms = (st.total_pause_ns / 1_000_000) as i64;
    let count = (st.young_collections + st.full_collections) as i64;
    let pages = (st.heap_bytes / 65536) as i64;
    let live = st.allocated_objects.saturating_sub(st.freed_objects) as i64;
    vec![
        ("count", count),
        ("time", ms),
        ("marking_time", ms),
        ("sweeping_time", 0),
        ("heap_allocated_pages", pages),
        ("heap_empty_pages", 0),
        ("heap_allocatable_slots", 0),
        ("heap_available_slots", live),
        ("heap_live_slots", live),
        ("heap_free_slots", 0),
        ("heap_final_slots", 0),
        ("heap_marked_slots", st.last_marked as i64),
        ("heap_eden_pages", pages),
        ("total_allocated_pages", pages),
        ("total_freed_pages", st.released_blocks as i64),
        ("total_allocated_objects", st.allocated_objects as i64),
        ("total_freed_objects", st.freed_objects as i64),
        ("malloc_increase_bytes", 0),
        ("malloc_increase_bytes_limit", 0),
        ("minor_gc_count", st.young_collections as i64),
        ("major_gc_count", st.full_collections as i64),
        ("compact_count", 0),
        ("read_barrier_faults", 0),
        ("total_moved_objects", 0),
        ("remembered_wb_unprotected_objects", 0),
        ("remembered_wb_unprotected_objects_limit", 0),
        ("old_objects", 0),
        ("old_objects_limit", 0),
        ("oldmalloc_increase_bytes", 0),
        ("oldmalloc_increase_bytes_limit", 0),
    ]
}
fn init_gc_surface(gc: Value) {
    def_s(gc, "start", -1, |th, _, _, _| { let _ = th.take_kw(); jdruby_gc::collect(true); Ok(Value::NIL) });
    def(gc, "garbage_collect", -1, |th, _, _, _| { let _ = th.take_kw(); jdruby_gc::collect(true); Ok(Value::NIL) });
    def_s(gc, "count", 0, |_, _, _, _| { let st = jdruby_gc::stats(); Ok(fix((st.young_collections + st.full_collections) as i64)) });
    // the collector cannot be switched off; the flag is tracked for the API
    def_s(gc, "enable", 0, |_, _, _, _| Ok(bool_v(gcs::set(&gcs::DISABLED, false))));
    def_s(gc, "disable", 0, |_, _, _, _| Ok(bool_v(gcs::set(&gcs::DISABLED, true))));
    def_s(gc, "stress", 0, |_, s, _, _| { let v = ivar_get(s, intern("__stress")); Ok(if v.is_nil() { Value::FALSE } else { v }) });
    def_s(gc, "stress=", 1, |_, s, a, _| { ivar_set_raw(s, intern("__stress"), a[0]); Ok(a[0]) });
    def_s(gc, "auto_compact", 0, |_, _, _, _| Ok(bool_v(gcs::get(&gcs::AUTO_COMPACT))));
    def_s(gc, "auto_compact=", 1, |_, _, a, _| { gcs::set(&gcs::AUTO_COMPACT, a[0].truthy()); Ok(a[0]) });
    def_s(gc, "measure_total_time", 0, |_, _, _, _| Ok(bool_v(gcs::get(&gcs::MEASURE))));
    def_s(gc, "measure_total_time=", 1, |_, _, a, _| { gcs::set(&gcs::MEASURE, a[0].truthy()); Ok(a[0]) });
    def_s(gc, "total_time", 0, |_, _, _, _| Ok(fix(jdruby_gc::stats().total_pause_ns as i64)));
    def_s(gc, "compact", 0, |th, _, _, _| { jdruby_gc::collect(true); let h = hash_new(); for k in ["considered", "moved", "moved_up", "moved_down"] { hash_set(th, h, intern(k), hash_new())?; } Ok(h) });
    def_s(gc, "latest_gc_info", -1, |th, _, a, _| {
        let h = hash_new();
        for (k, v) in [("major_by", Value::NIL), ("need_major_by", Value::NIL), ("gc_by", intern("method")), ("have_finalizer", Value::FALSE), ("immediate_sweep", Value::TRUE), ("state", intern("none")), ("weak_references_count", Value::fixnum(0)), ("retained_weak_references_count", Value::fixnum(0))] {
            hash_set(th, h, intern(k), v)?;
        }
        match a.first() {
            None => Ok(h),
            Some(&k) if is_hash(k) => { for (x, y) in hash_pairs(h) { hash_set(th, k, x, y)?; } Ok(k) }
            Some(&k) if k.is_static_sym() || is_kind(k, Kind::Symbol) => match hash_get(th, h, k)? {
                Some(v) => Ok(v),
                None => { let n = to_s_string(th, k)?; Err(th.arg_error(format!("unknown key: {}", n))) }
            },
            Some(_) => Err(th.type_error("non-hash or symbol given")),
        }
    });
    def_s(gc, "stat", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        let pairs = gc_stat_pairs();
        match a.first().copied() {
            None | Some(Value::NIL) => {
                let h = hash_new();
                for (k, v) in pairs { hash_set(th, h, intern(k), fix(v))?; }
                Ok(h)
            }
            Some(h) if is_hash(h) => {
                for (k, v) in pairs { hash_set(th, h, intern(k), fix(v))?; }
                Ok(h)
            }
            Some(k) if k.is_static_sym() || is_kind(k, Kind::Symbol) => {
                let n = to_s_string(th, k)?;
                match pairs.iter().find(|p| p.0 == n) {
                    Some(p) => Ok(fix(p.1)),
                    None => Err(th.arg_error(format!("unknown key: {}", n))),
                }
            }
            Some(_) => Err(th.type_error("non-hash or symbol given")),
        }
    });
    def_s(gc, "stat_heap", -1, |_, _, _, _| Ok(hash_new()));
    def_s(gc, "config", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        let cur = |th: &mut Thread| -> R<Value> { let h = hash_new(); hash_set(th, h, intern("implementation"), str_from("jdruby"))?; Ok(h) };
        match a.first().copied() {
            None | Some(Value::NIL) => cur(th),
            Some(h) if is_hash(h) => {
                if hash_get(th, h, intern("implementation"))?.is_some() {
                    return Err(th.arg_error("Attempting to set read-only key \"Implementation\""));
                }
                cur(th)
            }
            Some(_) => Err(th.arg_error("argument must be a Hash")),
        }
    });
    let prof = define_module_under(gc, "Profiler");
    def_s(prof, "enabled?", 0, |_, _, _, _| Ok(bool_v(gcs::get(&gcs::PROFILER))));
    def_s(prof, "enable", 0, |_, _, _, _| { gcs::set(&gcs::PROFILER, true); Ok(Value::NIL) });
    def_s(prof, "disable", 0, |_, _, _, _| { gcs::set(&gcs::PROFILER, false); Ok(Value::NIL) });
    def_s(prof, "clear", 0, |_, _, _, _| Ok(Value::NIL));
    def_s(prof, "result", 0, |_, _, _, _| Ok(str_from("")));
    def_s(prof, "report", -1, |_, _, _, _| Ok(Value::NIL));
    def_s(prof, "raw_data", 0, |_, _, _, _| Ok(ary_new(vec![])));
    def_s(prof, "total_time", 0, |_, _, _, _| Ok(float_new(0.0)));
}
/// ObjectSpace::WeakKeyMap: keys compared by eql?/hash; values held while the key is
/// (jdruby keeps both strongly: the collector has no ephemeron support).
fn init_weak_key_map(os: Value) {
    let wk = define_class_under(os, "WeakKeyMap", vm().c.object);
    fn h(th: &mut Thread, s: Value) -> R<Value> {
        let h = ivar_get(s, intern("__h"));
        if is_hash(h) {
            return Ok(h);
        }
        let _ = th;
        let h = hash_new();
        ivar_set_raw(s, intern("__h"), h);
        Ok(h)
    }
    fn collectable(v: Value) -> bool {
        v.is_heap() && !is_float(v) && !(v.is_static_sym())
    }
    def(wk, "[]=", 2, |th, s, a, _| {
        if !collectable(a[0]) {
            return Err(th.arg_error("WeakKeyMap keys must be garbage collectable"));
        }
        let m = h(th, s)?;
        hash_set(th, m, a[0], a[1])?;
        Ok(a[1])
    });
    def(wk, "[]", 1, |th, s, a, _| { let m = h(th, s)?; Ok(hash_get(th, m, a[0])?.unwrap_or(Value::NIL)) });
    def(wk, "key?", 1, |th, s, a, _| { let m = h(th, s)?; Ok(bool_v(hash_get(th, m, a[0])?.is_some())) });
    def(wk, "getkey", 1, |th, s, a, _| {
        let m = h(th, s)?;
        for (k, _) in hash_pairs(m) {
            if call_str(th, k, "eql?", &[a[0]])?.truthy() {
                return Ok(k);
            }
        }
        Ok(Value::NIL)
    });
    def(wk, "delete", 1, |th, s, a, b| {
        let m = h(th, s)?;
        if hash_get(th, m, a[0])?.is_some() {
            return call_str(th, m, "delete", a);
        }
        if b.truthy() {
            return yield1(th, b, a[0]);
        }
        Ok(Value::NIL)
    });
    def(wk, "clear", 0, |th, s, _, _| { let m = h(th, s)?; call_str(th, m, "clear", &[])?; Ok(s) });
    def(wk, "inspect", 0, |th, s, _, _| { let m = h(th, s)?; Ok(str_from(format!("#<ObjectSpace::WeakKeyMap size={}>", hash_len(m)))) });
}
pub fn init(args: &[String]) {
    let c = &vm().c;
    // Math
    let m = c.math;
    define_class_under(m, "DomainError", c.argument_error);
    const_set(m, intern("PI"), float_new(std::f64::consts::PI));
    const_set(m, intern("E"), float_new(std::f64::consts::E));
    macro_rules! m1 {
        ($name:expr, $f:expr) => {
            def_mf(m, $name, 1, |th, _, a, _| {
                let x = mf(th, a, 0)?;
                let f: fn(f64) -> f64 = $f;
                Ok(float_new(f(x)))
            });
        };
    }
    m1!("sin", f64::sin);
    m1!("cos", f64::cos);
    m1!("tan", f64::tan);
    m1!("atan", f64::atan);
    m1!("exp", f64::exp);
    m1!("sinh", f64::sinh);
    m1!("cosh", f64::cosh);
    m1!("tanh", f64::tanh);
    m1!("cbrt", f64::cbrt);
    m1!("asinh", f64::asinh);
    def_mf(m, "sqrt", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x < 0.0 { return Err(domain(th, "sqrt")); } Ok(float_new(x.sqrt())) });
    def_mf(m, "log", -1, |th, _, a, _| {
        check_args(th, a, 1, 2)?;
        let x = if is_bignum(a[0]) { int_to_f64(a[0]) } else { mf(th, a, 0)? };
        if x < 0.0 {
            return Err(domain(th, "log"));
        }
        if a.len() > 1 {
            let b = mf(th, a, 1)?;
            return Ok(float_new(x.ln() / b.ln()));
        }
        Ok(float_new(x.ln()))
    });
    def_mf(m, "log2", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x < 0.0 { return Err(domain(th, "log2")); } Ok(float_new(x.log2())) });
    def_mf(m, "log10", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x < 0.0 { return Err(domain(th, "log10")); } Ok(float_new(x.log10())) });
    def_mf(m, "asin", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if !(-1.0..=1.0).contains(&x) { return Err(domain(th, "asin")); } Ok(float_new(x.asin())) });
    def_mf(m, "acos", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if !(-1.0..=1.0).contains(&x) { return Err(domain(th, "acos")); } Ok(float_new(x.acos())) });
    def_mf(m, "acosh", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x < 1.0 { return Err(domain(th, "acosh")); } Ok(float_new(x.acosh())) });
    def_mf(m, "atanh", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if !(-1.0..=1.0).contains(&x) { return Err(domain(th, "atanh")); } Ok(float_new(x.atanh())) });
    def_mf(m, "atan2", 2, |th, _, a, _| { let (y, x) = (mf(th, a, 0)?, mf(th, a, 1)?); Ok(float_new(y.atan2(x))) });
    def_mf(m, "hypot", 2, |th, _, a, _| { let (y, x) = (mf(th, a, 0)?, mf(th, a, 1)?); Ok(float_new(y.hypot(x))) });
    def_mf(m, "pow", 2, |th, _, a, _| { let (y, x) = (mf(th, a, 0)?, mf(th, a, 1)?); Ok(float_new(y.powf(x))) });
    def_mf(m, "floor", 1, |th, _, a, _| { let x = mf(th, a, 0)?; Ok(float_new(x.floor())) });
    // Process
    let p = c.process;
    const_set(p, intern("CLOCK_REALTIME"), Value::fixnum(0));
    const_set(p, intern("CLOCK_MONOTONIC"), Value::fixnum(1));
    const_set(p, intern("CLOCK_PROCESS_CPUTIME_ID"), Value::fixnum(2));
    const_set(p, intern("CLOCK_THREAD_CPUTIME_ID"), Value::fixnum(3));
    def_mf(p, "clock_gettime", -1, clock_gettime);
    def_mf(p, "pid", 0, |_, _, _, _| Ok(fix(std::process::id() as i64)));
    def_mf(p, "exit", -1, |th, _, a, b| { let k = vm().c.kernel; call_blk(th, k, intern("exit"), a, b) });

    gvar_readonly("$$", |_| Ok(fix(std::process::id() as i64)));
    // ObjectSpace / GC
    let os = c.object_space;
    def_mf(os, "garbage_collect", -1, |_, _, _, _| { jdruby_gc::collect(true); Ok(Value::NIL) });
    def_mf(os, "count_objects", -1, crate::kernel::os_count_objects);
    def_mf(os, "each_object", -1, crate::kernel::os_each_object);
    def_mf(os, "define_finalizer", -1, |_, _, a, _| Ok(ary_new(vec![Value::fixnum(0), arg(a, 1)])));
    def_mf(os, "undefine_finalizer", 1, |_, _, a, _| Ok(a[0]));
    let wm = define_class_under(os, "WeakMap", c.object);
    include_module(main_thread(), wm, c.enumerable).ok();
    let wmh = |th: &mut Thread, s: Value| -> R<Value> { let h = ivar_get(s, intern("__h")); if is_hash(h) { return Ok(h); } let h = hash_new(); call_str(th, h, "compare_by_identity", &[])?; ivar_set_raw(s, intern("__h"), h); Ok(h) };
    let _ = wmh;
    def(wm, "[]=", 2, |th, s, a, _| { let h = { let h = ivar_get(s, intern("__h")); if is_hash(h) { h } else { let h = hash_new(); call_str(th, h, "compare_by_identity", &[])?; ivar_set_raw(s, intern("__h"), h); h } }; hash_set(th, h, a[0], a[1])?; Ok(a[1]) });
    def(wm, "[]", 1, |th, s, a, _| { let h = ivar_get(s, intern("__h")); if !is_hash(h) { return Ok(Value::NIL); } Ok(hash_get(th, h, a[0])?.unwrap_or(Value::NIL)) });
    for (n, m) in [("key?", "key?"), ("include?", "key?"), ("member?", "key?"), ("size", "size"), ("length", "size"), ("keys", "keys"), ("values", "values"), ("delete", "delete")] {
        let f: RFn = match m {
            "key?" => |th, s, a, _| { let h = ivar_get(s, intern("__h")); if !is_hash(h) { return Ok(Value::FALSE); } call_str(th, h, "key?", a) },
            "size" => |_, s, _, _| { let h = ivar_get(s, intern("__h")); Ok(usz(if is_hash(h) { hash_len(h) } else { 0 })) },
            "keys" => |th, s, _, _| { let h = ivar_get(s, intern("__h")); if !is_hash(h) { return Ok(ary_new(vec![])); } call_str(th, h, "keys", &[]) },
            "values" => |th, s, _, _| { let h = ivar_get(s, intern("__h")); if !is_hash(h) { return Ok(ary_new(vec![])); } call_str(th, h, "values", &[]) },
            _ => |th, s, a, _| { let h = ivar_get(s, intern("__h")); if !is_hash(h) { return Ok(Value::NIL); } call_str(th, h, "delete", a) },
        };
        def(wm, n, if m == "key?" || m == "delete" { 1 } else { 0 }, f);
    }
    def(wm, "each", 0, |th, s, _, b| { let h = ivar_get(s, intern("__h")); if is_hash(h) { for (k, v) in hash_pairs(h) { yield_(th, b, &[k, v])?; } } Ok(s) });
    // each_key/each_value/each_pair delegate to the backing Hash with the block
    // (activerecord's connection pool reaper uses WeakMap#each_key)
    def(wm, "each_pair", 0, |th, s, _, b| { let h = ivar_get(s, intern("__h")); if is_hash(h) { call_blk(th, h, intern("each_pair"), &[], b)?; } Ok(s) });
    def(wm, "each_key", 0, |th, s, _, b| { let h = ivar_get(s, intern("__h")); if is_hash(h) { call_blk(th, h, intern("each_key"), &[], b)?; } Ok(s) });
    def(wm, "each_value", 0, |th, s, _, b| { let h = ivar_get(s, intern("__h")); if is_hash(h) { call_blk(th, h, intern("each_value"), &[], b)?; } Ok(s) });
    def(wm, "inspect", 0, |_, s, _, _| Ok(str_from(format!("#<ObjectSpace::WeakMap:0x{:016x}>", s.0))));
    // Signal
    let sg = c.signal;
    const SIGS: [(&str, i64); 31] = [("EXIT", 0), ("HUP", 1), ("INT", 2), ("QUIT", 3), ("ILL", 4), ("TRAP", 5), ("ABRT", 6), ("IOT", 6), ("BUS", 7), ("FPE", 8), ("KILL", 9), ("USR1", 10), ("SEGV", 11), ("USR2", 12), ("PIPE", 13), ("ALRM", 14), ("TERM", 15), ("STKFLT", 16), ("CHLD", 17), ("CLD", 17), ("CONT", 18), ("STOP", 19), ("TSTP", 20), ("TTIN", 21), ("TTOU", 22), ("URG", 23), ("XCPU", 24), ("XFSZ", 25), ("VTALRM", 26), ("PROF", 27), ("WINCH", 28)];
    def_mf(sg, "list", 0, |th, _, _, _| { let h = hash_new(); for (n, v) in SIGS { hash_set(th, h, str_from(n), fix(v))?; } for (n, v) in [("IO", 29), ("POLL", 29), ("PWR", 30), ("SYS", 31)] { hash_set(th, h, str_from(n), fix(v))?; } Ok(h) });
    def_mf(sg, "signame", 1, |th, _, a, _| { let n = expect_int(th, a[0])?; Ok(SIGS.iter().find(|x| x.1 == n).map_or(Value::NIL, |x| str_from(x.0))) });
    let trap: RFn = |th, _, a, b| {
        check_args(th, a, 1, 2)?;
        let name = if is_integer(a[0]) { expect_int(th, a[0])?.to_string() } else { str_lossy(to_s(th, a[0])?).trim_start_matches("SIG").to_string() };
        let known = SIGS.iter().any(|x| x.0 == name || x.1.to_string() == name);
        if !known {
            return Err(th.arg_error(format!("unsupported signal 'SIG{}'", name)));
        }
        if name == "KILL" || name == "STOP" || name == "9" || name == "19" {
            return Err(th.arg_error(format!("can't trap reserved signal: SIG{}", name)));
        }
        let store = { let h = ivar_get(vm().c.signal, intern("__traps")); if is_hash(h) { h } else { let h = hash_new(); ivar_set_raw(vm().c.signal, intern("__traps"), h); h } };
        let key = str_from(&name);
        let old = hash_get(th, store, key)?.unwrap_or(str_from("DEFAULT"));
        let new = if a.len() > 1 { a[1] } else { b };
        hash_set(th, store, key, new)?;
        if name == "EXIT" || name == "0" {
            if is_proc(new) {
                vm().at_exit.push(new);
            }
        }
        Ok(if old.is_nil() { str_from("DEFAULT") } else { old })
    };
    def_mf(sg, "trap", -1, trap);
    def_mf(vm().c.kernel, "trap", -1, trap);
    init_gc_surface(c.gc);
    init_weak_key_map(os);
    // ENV: a Hash snapshot with write-through for []=/delete
    let env = hash_new();
    let th = main_thread();
    for (k, v) in std::env::vars() {
        let _ = hash_set(th, env, freeze(str_from(&k)), freeze(str_from(&v)));
    }
    let esc = singleton_class_of(env).unwrap();
    def(esc, "[]=", 2, |th, s, a, _| {
        let k = expect_string(th, a[0])?;
        // std::env::set_var panics on these; CRuby raises (ruby/spec core/env/element_set)
        if k.contains('\0') {
            return Err(th.arg_error("bad environment variable name: contains null byte"));
        }
        if a[1].is_nil() {
            if !k.is_empty() && !k.contains('=') {
                unsafe { std::env::remove_var(&k) };
            }
            hash_delete(th, s, a[0])?;
            env_changed(&k);
            return Ok(Value::NIL);
        }
        let v = expect_string(th, a[1])?;
        if v.contains('\0') {
            return Err(th.arg_error("bad environment variable value: contains null byte"));
        }
        if k.is_empty() || k.contains('=') {
            return Err(th.raise(crate::exception::errno_class(libc::EINVAL), format!("Invalid argument - setenv({})", k)));
        }
        unsafe { std::env::set_var(&k, &v) };
        hash_set(th, s, freeze(str_from(&k)), freeze(str_from(&v)))?;
        env_changed(&k);
        Ok(a[1])
    });
    def(esc, "store", 2, |th, s, a, _| call_str(th, s, "[]=", a));
    def(esc, "delete", 1, |th, s, a, _| { let k = expect_string(th, a[0])?; if !k.is_empty() && !k.contains(['=', '\0']) { unsafe { std::env::remove_var(&k) }; } let r = hash_delete(th, s, a[0])?.unwrap_or(Value::NIL); env_changed(&k); Ok(r) });
    def(esc, "inspect", 0, |th, s, _, _| crate::hash::hash_inspect(th, s));
    def(esc, "to_s", 0, |_, _, _, _| Ok(str_from("ENV")));
    def(esc, "to_h", 0, |_, s, _, _| { let h = hash_new(); hash_copy_into(h, s); Ok(h) });
    const_set(c.object, intern("ENV"), env);
    // ARGV / program globals
    let argv = ary_collect(args.iter().map(|a| str_from(a)));
    const_set(c.object, intern("ARGV"), argv);
    gvar_define("$*", argv, None, None);
    let prog = str_from(vm().args.first().cloned().unwrap_or_else(|| "-".into()));
    gvar_define("$0", prog, None, Some(|th, v| {
        let s = expect_str(th, v)?;
        gstore("$0", freeze(str_from_vec(str_bytes(s).to_vec(), str_enc(s))));
        Ok(())
    }));
    gvar_alias(intern("$PROGRAM_NAME"), intern("$0"));
    // special globals with CRuby's setter checks (type, frozen copies, deprecation warnings)
    gvar_define("$,", Value::NIL, None, Some(|th, v| str_global_set(th, v, "$,", "$,", false)));
    gvar_define("$;", Value::NIL, None, Some(|th, v| {
        if !v.is_nil() && !is_string(v) && !crate::regexp::is_regexp(v) {
            return Err(th.type_error("value of $; must be String or Regexp"));
        }
        if !v.is_nil() {
            crate::kernel::warn_deprecated(th, "'$;' is deprecated")?;
        }
        gstore("$;", v);
        Ok(())
    }));
    gvar_define("$DEBUG", Value::FALSE, None, None);
    gvar_alias(intern("$-d"), intern("$DEBUG"));
    gvar_define("$VERBOSE", Value::FALSE, None, Some(|_, v| {
        gstore("$VERBOSE", if v.is_nil() { v } else { bool_v(v.truthy()) });
        Ok(())
    }));
    gvar_alias(intern("$-v"), intern("$VERBOSE"));
    gvar_alias(intern("$-w"), intern("$VERBOSE"));
    let default_rs = freeze(str_from("\n"));
    gvar_define("$%default_rs", default_rs, None, None);
    gvar_define("$/", default_rs, None, Some(|th, v| str_global_set(th, v, "$/", "$/", true)));
    gvar_define("$-0", Value::NIL, Some(|_| Ok(gvar_raw("$/"))), Some(|th, v| str_global_set(th, v, "$-0", "$/", true)));
    gvar_define("$LOAD_PATH", ary_collect(default_load_path().into_iter().map(str_from)), None, None);
    // features CRuby 4.0 provides at boot (core/kernel/require_spec "provided features")
    let provided = ["enumerator.so", "thread.rb", "fiber.so", "rational.so", "complex.so", "pathname.so", "ruby2_keywords.rb", "set.rb"];
    gvar_define("$LOADED_FEATURES", ary_collect(provided.into_iter().map(str_from)), None, None);
    // CRuby: $LOAD_PATH.resolve_feature_path(f) -> [:rb | :so, path] or LoadError (RubyGems'
    // activate_and_load_bin_path calls it for every bundler binstub)
    def_s(gvar_raw("$LOAD_PATH"), "resolve_feature_path", 1, |th, _, a, _| {
        let n = expect_string(th, a[0])?;
        match resolve_feature(&n) {
            Some(p) => {
                let k = if p.ends_with(".rb") { "rb" } else { "so" };
                Ok(ary_new(vec![intern(k), str_from(&p)]))
            }
            None => Ok(Value::NIL), // CRuby 3.1+: nil when not found
        }
    });
    for n in ["$LOAD_PATH", "$LOADED_FEATURES"] {
        if let Some(g) = vm().globals.get_mut(&intern(n).0) {
            g.readonly = true;
        }
    }
    gvar_readonly("$:", |_| Ok(gvar_raw("$LOAD_PATH")));
    gvar_readonly("$-I", |_| Ok(gvar_raw("$LOAD_PATH")));
    gvar_readonly("$\"", |_| Ok(gvar_raw("$LOADED_FEATURES")));
    gvar_readonly("$-a", |_| Ok(Value::FALSE));
    gvar_readonly("$-l", |_| Ok(Value::FALSE));
    gvar_readonly("$-p", |_| Ok(Value::FALSE));
    gvar_readonly("$FILENAME", |th| {
        let o = vm().c.object;
        match const_get_own(o, intern("ARGF")) {
            Some(a) => call(th, a, intern("filename"), &[]),
            None => Ok(str_from("-")),
        }
    });
    gvar_define("$=", Value::FALSE, Some(|th| { crate::kernel::warn_deprecated(th, "variable $= is no longer effective")?; Ok(Value::FALSE) }), Some(|th, _| crate::kernel::warn_deprecated(th, "variable $= is no longer effective")));
    gvar_readonly("$!", |th| Ok(th.errinfo));
    gvar_define("$@", Value::NIL, Some(|th| Ok(if th.errinfo.truthy() { ivar_get(th.errinfo, sym::IV_BT) } else { Value::NIL })), Some(|th, v| {
        let e = th.errinfo;
        if e.is_nil() {
            return Err(th.arg_error("$! not set"));
        }
        call(th, e, intern("set_backtrace"), &[v])?;
        Ok(())
    }));
    fn gstore(name: &str, v: Value) {
        if let Some(g) = vm().globals.get_mut(&intern(name).0) {
            g.val = v;
        }
    }
    /// `$/ $-0 $\ $,`: nil or a String (no #to_str), deprecation warning when non-nil;
    /// separators are stored as frozen strings (the shared default "\n" stays as is).
    fn str_global_set(th: &mut Thread, v: Value, name: &str, store: &str, frozen: bool) -> R<()> {
        if !v.is_nil() && !is_string(v) {
            return Err(th.type_error(format!("value of {} must be String", name)));
        }
        if !v.is_nil() {
            crate::kernel::warn_deprecated(th, &format!("'{}' is deprecated", name))?;
        }
        if frozen && is_string(v) && str_bytes(v).as_slice() == b"\n" {
            gstore(store, gvar_raw("$%default_rs"));
            return Ok(());
        }
        let v = if frozen && is_string(v) && !is_frozen(v) { freeze(str_from_vec(str_bytes(v).to_vec(), str_enc(v))) } else { v };
        gstore(store, v);
        Ok(())
    }
    gvar_define("$~", Value::NIL, Some(|th| Ok(last_match(th))), Some(|th, v| { set_last_match(th, v); Ok(()) }));
    gvar_define("$_", Value::NIL, Some(|th| Ok(last_line(th))), Some(|th, v| { set_last_line(th, v); Ok(()) }));
    let o = c.object;
    for (n, v) in [("RUBY_VERSION", "4.0.0"), ("RUBY_PLATFORM", "x86_64-linux"), ("RUBY_ENGINE", "ruby"), ("RUBY_RELEASE_DATE", "2025-12-25"), ("RUBY_COPYRIGHT", "jdruby - Copyright (C) 2026"), ("RUBY_DESCRIPTION", "jdruby 0.1.0 (ruby 4.0.0 compatible) [x86_64-linux]"), ("RUBY_ENGINE_VERSION", "4.0.0"), ("RUBY_REVISION", "jdruby"), ("JDRUBY_VERSION", "0.1.0")] {
        const_set(o, intern(n), freeze(str_from(v)));
    }
    const_set(o, intern("RUBY_PATCHLEVEL"), Value::fixnum(0));
    // Module#const_added default (private no-op, so `super` from an override works)
    def_private(c.module, "const_added", 1, |_, _, _, _| Ok(Value::NIL));
    // Set
    let set = c.set;
    include_module(main_thread(), set, c.enumerable).ok();
    def_private(set, "initialize", -1, |th, s, a, b| {
        let h = set_h(s);
        if let Some(&src) = a.first() {
            if !src.is_nil() {
                for x in set_arg_items(th, src)? {
                    let x = if b.truthy() { yield1(th, b, x)? } else { x };
                    hash_set(th, h, x, Value::TRUE)?;
                }
            }
        }
        Ok(Value::NIL)
    });
    def_s(set, "[]", -1, |th, _, a, _| set_from(th, a));
    for (n, ar, f) in [
        ("select!", 0, (|th: &mut Thread, s: Value, _a: &[Value], b: Value| set_filter(th, s, b, true, true)) as RFn),
        ("filter!", 0, |th, s, _, b| set_filter(th, s, b, true, true)),
        ("keep_if", 0, |th, s, _, b| set_filter(th, s, b, true, false)),
        ("reject!", 0, |th, s, _, b| set_filter(th, s, b, false, true)),
        ("delete_if", 0, |th, s, _, b| set_filter(th, s, b, false, false)),
        ("map!", 0, |th, s, _, b| { need_block!(th, b, s, "map!", &[]); check_frozen(th, s)?; let items = ary_collect(set_items(s).into_iter()); let h = set_h(s); let out = ary_new(vec![]); for x in ary_ref(items).clone() { let v = yield1(th, b, x)?; ary_push(out, v); } hash_clear(h); for v in ary_ref(out).clone() { hash_set(th, h, v, Value::TRUE)?; } Ok(s) }),
        ("collect!", 0, |th, s, a, b| call_blk(th, s, intern("map!"), a, b)),
        ("subtract", 1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); for x in set_arg_items(th, a[0])? { hash_delete(th, h, x)?; } Ok(s) }),
        ("classify", 0, |th, s, _, b| { need_block!(th, b, s, "classify", &[]); let out = hash_new(); for x in set_items(s) { let k = yield1(th, b, x)?; let cur = match hash_get(th, out, k)? { Some(v) => v, None => { let n = set_from(th, &[])?; hash_set(th, out, k, n)?; n } }; let ch = set_h(cur); hash_set(th, ch, x, Value::TRUE)?; } Ok(out) }),
        ("divide", 0, |th, s, _, b| { need_block!(th, b, s, "divide", &[]); let h = call_blk(th, s, intern("classify"), &[], b)?; let vals: Vec<Value> = hash_pairs(h).into_iter().map(|p| p.1).collect(); set_from(th, &vals) }),
        ("flatten", 0, |th, s, _, _| { let out = set_from(th, &[])?; let oh = set_h(out); let mut stack = set_items(s); stack.reverse(); while let Some(x) = stack.pop() { if is_kind(x, Kind::Object) && is_a(x, vm().c.set) { let mut inner = set_items(x); inner.reverse(); stack.extend(inner); } else { hash_set(th, oh, x, Value::TRUE)?; } } Ok(out) }),
        ("join", -1, |th, s, a, _| { let arr = ary_collect(set_items(s).into_iter()); call_str(th, arr, "join", a) }),
        ("compare_by_identity", 0, |th, s, _, _| { let h = set_h(s); call_str(th, h, "compare_by_identity", &[])?; Ok(s) }),
        ("compare_by_identity?", 0, |th, s, _, _| { let h = set_h(s); call_str(th, h, "compare_by_identity?", &[]) }),
        ("filter_map", 0, |th, s, _, b| { need_block!(th, b, s, "filter_map", &[]); let out = ary_new(vec![]); for x in set_items(s) { let v = yield1(th, b, x)?; if v.truthy() { ary_push(out, v); } } Ok(out) }),
        ("min", -1, |th, s, a, b| { let arr = ary_collect(set_items(s).into_iter()); call_blk(th, arr, intern("min"), a, b) }),
        ("max", -1, |th, s, a, b| { let arr = ary_collect(set_items(s).into_iter()); call_blk(th, arr, intern("max"), a, b) }),
        ("sort", 0, |th, s, _, b| { let arr = ary_collect(set_items(s).into_iter()); call_blk(th, arr, intern("sort"), &[], b) }),
        ("first", -1, |th, s, a, _| { let arr = ary_collect(set_items(s).into_iter()); call_str(th, arr, "first", a) }),
        ("reset", 0, |th, s, _, _| { let h = set_h(s); call_str(th, h, "rehash", &[])?; Ok(s) }),
        ("add", 1, (|th: &mut Thread, s: Value, a: &[Value], _b: Value| { check_frozen(th, s)?; let h = set_h(s); hash_set(th, h, a[0], Value::TRUE)?; Ok(s) }) as RFn),
        ("<<", 1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); hash_set(th, h, a[0], Value::TRUE)?; Ok(s) }),
        ("add?", 1, |th, s, a, _| { let h = set_h(s); if hash_get(th, h, a[0])?.is_some() { return Ok(Value::NIL); } hash_set(th, h, a[0], Value::TRUE)?; Ok(s) }),
        ("delete", 1, |th, s, a, _| { let h = set_h(s); hash_delete(th, h, a[0])?; Ok(s) }),
        ("delete?", 1, |th, s, a, _| { let h = set_h(s); Ok(if hash_delete(th, h, a[0])?.is_some() { s } else { Value::NIL }) }),
        ("include?", 1, |th, s, a, _| { let h = set_h(s); Ok(bool_v(hash_get(th, h, a[0])?.is_some())) }),
        ("member?", 1, |th, s, a, _| { let h = set_h(s); Ok(bool_v(hash_get(th, h, a[0])?.is_some())) }),
        ("===", 1, |th, s, a, _| { let h = set_h(s); Ok(bool_v(hash_get(th, h, a[0])?.is_some())) }),
        ("size", 0, |_, s, _, _| Ok(usz(hash_len(set_h(s))))),
        ("length", 0, |_, s, _, _| Ok(usz(hash_len(set_h(s))))),
        ("count", -1, |th, s, a, b| { if a.is_empty() && b.is_nil() { return Ok(usz(hash_len(set_h(s)))); } let m = find_method(vm().c.enumerable, intern("count")).unwrap(); invoke(th, s, m, a, b, false) }),
        ("empty?", 0, |_, s, _, _| Ok(bool_v(hash_len(set_h(s)) == 0))),
        ("each", 0, |th, s, _, b| { need_block!(th, b, s, "each", &[]); for x in set_items(s) { yield1(th, b, x)?; } Ok(s) }),
        ("to_a", 0, |_, s, _, _| Ok(ary_new(set_items(s)))),
        ("to_set", 0, |_, s, _, _| Ok(s)),
        ("dup", 0, |th, s, _, _| set_from(th, &set_items(s))),
        ("|", 1, |th, s, a, _| { let mut v = set_items(s); v.extend(set_arg_items(th, a[0])?); set_from(th, &v) }),
        ("union", 1, |th, s, a, _| { let mut v = set_items(s); v.extend(set_arg_items(th, a[0])?); set_from(th, &v) }),
        ("+", 1, |th, s, a, _| { let mut v = set_items(s); v.extend(set_arg_items(th, a[0])?); set_from(th, &v) }),
        ("merge", -1, |th, s, a, _| { let h = set_h(s); for &o in a { for x in set_arg_items(th, o)? { hash_set(th, h, x, Value::TRUE)?; } } Ok(s) }),
        ("&", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let o = set_from(th, &items)?; let oh = set_h(o); let mut v = vec![]; for x in set_items(s) { if hash_get(th, oh, x)?.is_some() { v.push(x); } } set_from(th, &v) }),
        ("intersection", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let o = set_from(th, &items)?; let oh = set_h(o); let mut v = vec![]; for x in set_items(s) { if hash_get(th, oh, x)?.is_some() { v.push(x); } } set_from(th, &v) }),
        ("-", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let o = set_from(th, &items)?; let oh = set_h(o); let mut v = vec![]; for x in set_items(s) { if hash_get(th, oh, x)?.is_none() { v.push(x); } } set_from(th, &v) }),
        ("difference", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let o = set_from(th, &items)?; let oh = set_h(o); let mut v = vec![]; for x in set_items(s) { if hash_get(th, oh, x)?.is_none() { v.push(x); } } set_from(th, &v) }),
        ("subset?", 1, |th, s, a, _| { let oh = set_h(a[0]); for x in set_items(s) { if hash_get(th, oh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("intersect?", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let sh = set_h(s); for x in items { if hash_get(th, sh, x)?.is_some() { return Ok(Value::TRUE); } } Ok(Value::FALSE) }),
        ("disjoint?", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let sh = set_h(s); for x in items { if hash_get(th, sh, x)?.is_some() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("<", 1, |th, s, a, _| { let le = call_str(th, s, "<=", a)?; Ok(bool_v(le.truthy() && hash_len(set_h(s)) < hash_len(set_h(a[0])))) }),
        ("proper_subset?", 1, |th, s, a, _| { let le = call_str(th, s, "<=", a)?; Ok(bool_v(le.truthy() && hash_len(set_h(s)) < hash_len(set_h(a[0])))) }),
        (">", 1, |th, s, a, _| { let ge = call_str(th, a[0], "<=", &[s])?; Ok(bool_v(ge.truthy() && hash_len(set_h(s)) > hash_len(set_h(a[0])))) }),
        ("proper_superset?", 1, |th, s, a, _| { let ge = call_str(th, a[0], "<=", &[s])?; Ok(bool_v(ge.truthy() && hash_len(set_h(s)) > hash_len(set_h(a[0])))) }),
        ("<=>", 1, |th, s, a, _| { if !is_a(a[0], vm().c.set) { return Ok(Value::NIL); } let le = call_str(th, s, "<=", a)?.truthy(); let ge = call_str(th, a[0], "<=", &[s])?.truthy(); Ok(match (le, ge) { (true, true) => fix(0), (true, false) => fix(-1), (false, true) => fix(1), _ => Value::NIL }) }),
        ("<=", 1, |th, s, a, _| { let oh = set_h(a[0]); for x in set_items(s) { if hash_get(th, oh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("^", 1, |th, s, a, _| {
            let out = call_str(th, s, "dup", &[])?;
            for x in crate::enumerable::to_vec(th, a[0])? {
                if call_str(th, s, "include?", &[x])?.truthy() { call_str(th, out, "delete", &[x])?; } else { call_str(th, out, "add", &[x])?; }
            }
            Ok(out)
        }),
        ("superset?", 1, |th, s, a, _| { let sh = set_h(s); for x in set_items(a[0]) { if hash_get(th, sh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        (">=", 1, |th, s, a, _| { let sh = set_h(s); for x in set_items(a[0]) { if hash_get(th, sh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("==", 1, |th, s, a, _| { if !(is_kind(a[0], Kind::Object) && is_a(a[0], vm().c.set)) { return Ok(Value::FALSE); } if hash_len(set_h(s)) != hash_len(set_h(a[0])) { return Ok(Value::FALSE); } let oh = set_h(a[0]); for x in set_items(s) { if hash_get(th, oh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("hash", 0, |th, s, _, _| { let mut h: u64 = 7; for x in set_items(s) { h = h.wrapping_add(key_hash(th, x, false)?); } Ok(Value::fixnum((h >> 2) as i64)) }),
        ("eql?", 1, |th, s, a, b| call_blk(th, s, sym::EQ, a, b)),
        ("inspect", 0, |th, s, _, _| { let items = set_items(s); let mut parts = vec![]; for x in items { parts.push(inspect_str(th, x)?); } Ok(str_from(format!("Set[{}]", parts.join(", ")))) }),
        ("to_s", 0, |th, s, _, _| call(th, s, sym::INSPECT, &[])),
        ("clear", 0, |_, s, _, _| { hash_clear(set_h(s)); Ok(s) }),
        ("replace", 1, |th, s, a, _| { check_frozen(th, s)?; let items = set_arg_items(th, a[0])?; let _g = root_scope(); root_all(&items); let h = set_h(s); hash_clear(h); for x in items { hash_set(th, h, x, Value::TRUE)?; } Ok(s) }),
        ("freeze", 0, |_, s, _, _| { freeze(set_h(s)); Ok(freeze(s)) }),
    ] {
        def(set, n, ar, f);
    }
    vm().builtin_features.insert("set".into(), |_| Ok(()));
    // Core classes written in Ruby (lib/jdruby/*.rb), loaded on first use.
    let th = main_thread();
    let _ = call(th, c.object, intern("autoload"), &[intern("Pathname"), str_from("jdruby/pathname")]);
    let _ = call(th, c.object, intern("autoload"), &[intern("ARGF"), str_from("jdruby/argf")]);
    let _ = call(th, c.object, intern("autoload"), &[intern("Ractor"), str_from("jdruby/ractor")]);
    let _ = call(th, c.object, intern("autoload"), &[intern("ErrorHighlight"), str_from("jdruby/error_highlight")]);
    // CRuby boots did_you_mean; here it loads on first reference (actionview's
    // Template::Error checks defined?(DidYouMean::Correctable) for "Did you mean?" hints)
    let _ = call(th, c.object, intern("autoload"), &[intern("DidYouMean"), str_from("did_you_mean")]);
    // CRuby has RbConfig loaded whenever RubyGems is; RubyGems boots lazily here
    let _ = call(th, c.object, intern("autoload"), &[intern("RbConfig"), str_from("rbconfig")]);
    def_private(c.kernel, "Pathname", 1, |th, _, a, _| {
        let pc = call(th, vm().c.object, intern("const_get"), &[intern("Pathname")])?;
        if is_a(a[0], pc) {
            return Ok(a[0]);
        }
        call(th, pc, sym::NEW, &[a[0]])
    });
    // Kernel#__dir__ as a real method (the lowering inlines bare __dir__ except inside eval,
    // which then calls this): dirname of the caller's file, realpath'ed when it exists.
    def_private(c.kernel, "__dir__", 0, |th, _, _, _| {
        let (f, _) = current_location(th);
        if f == "-" || f.starts_with('(') {
            return Ok(Value::NIL);
        }
        let p = std::path::Path::new(&f);
        let full = if p.exists() { std::path::PathBuf::from(canon(p)) } else { p.to_path_buf() };
        Ok(str_from(&full.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|| ".".into())))
    });
    for f in ["enumerator", "rational", "complex", "thread", "fiber", "ruby2_keywords", "stringio_dummy"] {
        vm().builtin_features.insert(f.into(), |_| Ok(()));
    }
}

/// ENV["TZ"] changes must reach localtime_r (glibc reads TZ once unless tzset is called)
fn env_changed(k: &str) {
    if k == "TZ" {
        extern "C" {
            fn tzset();
        }
        unsafe { tzset() };
    }
}

/// Default `$LOAD_PATH` (see lib/README.md):
/// 1. `$JDRUBY_LIB` (':'-separated) when set;
/// 2. installed layout next to the executable: `<exe>/../lib/jdruby/{site,jdruby,4.0}`;
/// 3. development layout: this repo's `lib/` (jdruby's own replacements, found via the
///    build-time manifest dir) and the synced reference stdlib `<repo>/../stdlib-4.0`
///    (written by `tools/stdlib_sync.sh`).
/// Our replacements always come before the reference copy.
pub fn default_load_path() -> Vec<String> {
    use std::path::PathBuf;
    let mut out: Vec<String> = vec![];
    let mut add = |p: PathBuf| {
        if p.is_dir() {
            let s = std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy().into_owned();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    };
    if let Ok(v) = std::env::var("JDRUBY_LIB") {
        for d in v.split(':').filter(|d| !d.is_empty()) {
            add(PathBuf::from(d));
        }
    }
    if let Some(prefix) = std::env::current_exe().ok().and_then(|e| e.parent().and_then(|b| b.parent()).map(|p| p.to_path_buf())) {
        for sub in ["site", "jdruby", "4.0"] {
            add(prefix.join("lib").join("jdruby").join(sub));
        }
    }
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    add(repo.join("lib"));
    add(repo.join("..").join("stdlib-4.0"));
    out
}
