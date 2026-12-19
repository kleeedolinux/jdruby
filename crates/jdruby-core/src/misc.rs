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
    th.raise(c, format!("Numerical argument is out of domain - {}", name))
}
/// Split a very large Integer into a finite mantissa and a power of two
/// before converting it to double for a logarithm.
fn log_operand(th: &mut Thread, v: Value, name: &str) -> R<(f64, f64)> {
    let (x, exp) = if is_bignum(v) && rbig(v).n.bits() > 1023 {
        use num_traits::ToPrimitive;
        let n = &rbig(v).n;
        let shift = n.bits() - 64;
        ((n >> shift).to_f64().unwrap(), shift as f64)
    } else {
        (mf(th, &[v], 0)?, 0.0)
    };
    if x < 0.0 {
        return Err(domain(th, name));
    }
    Ok((x, exp))
}

// ---- Process ----------------------------------------------------------------------------
thread_local! { static LAST_STATUS: std::cell::Cell<i64> = const { std::cell::Cell::new(0) }; }
pub fn set_last_status(s: i64) {
    LAST_STATUS.with(|c| c.set(s));
}
fn clock_gettime(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    crate::process::clock(th, a, false)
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
    set_new_with(th, vm().c.set, v)
}
fn set_new_with(th: &mut Thread, cls: Value, v: &[Value]) -> R {
    let _scope = root_scope();
    root_all(v);
    let s = root(new_object(cls));
    let h = set_h(s);
    for &x in v {
        hash_set(th, h, x, Value::TRUE)?;
    }
    Ok(s)
}
fn set_items(s: Value) -> Vec<Value> {
    hash_pairs(set_h(s)).into_iter().map(|p| p.0).collect()
}
fn set_empty_like(s: Value) -> Value {
    let result = new_object(obj_class(s));
    rhash(set_h(result)).h.cmp_id = rhash(set_h(s)).h.cmp_id;
    result
}
fn set_replace(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_frozen(th, s)?;
    let h = set_h(s);
    if rhash(h).h.iter_lev > 0 {
        return Err(th.runtime_error("can't replace set during iteration"));
    }
    if is_a(a[0], vm().c.set) {
        hash_copy_into(h, set_h(a[0]));
    } else {
        let items = set_arg_items(th, a[0])?;
        let _g = root_scope();
        root_all(&items);
        hash_clear(h);
        for x in items {
            hash_set(th, h, x, Value::TRUE)?;
        }
    }
    Ok(s)
}
fn set_binary(th: &mut Thread, s: Value, other: Value, op: char) -> R {
    let _scope = root_scope();
    let out = root(set_empty_like(s));
    let h = set_h(out);
    let src = set_h(s);
    if op != '&' {
        hash_copy_into(h, src);
    }
    let items = set_arg_items(th, other)?;
    root_all(&items);
    for x in items {
        match op {
            '&' if hash_get(th, src, x)?.is_none() => continue,
            '-' => { hash_delete(th, h, x)?; }
            '^' if hash_get(th, src, x)?.is_some() => { hash_delete(th, h, x)?; }
            _ => { hash_set(th, h, x, Value::TRUE)?; }
        }
    }
    Ok(out)
}
fn set_classify(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "classify", &[]);
    let out = hash_new();
    hash_each(th, set_h(s), |th, x, _| {
        let key = yield1(th, b, x)?;
        let subset = match hash_get(th, out, key)? {
            Some(v) => v,
            None => {
                let v = set_empty_like(s);
                hash_set(th, out, key, v)?;
                v
            }
        };
        hash_set(th, set_h(subset), x, Value::TRUE)?;
        Ok(())
    })?;
    Ok(out)
}
fn set_divide(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "divide", &[]);
    if proc_arity(b) != 2 {
        let groups = set_classify(th, s, &[], b)?;
        let subsets: Vec<Value> = hash_pairs(groups).into_iter().map(|p| p.1).collect();
        return set_from(th, &subsets);
    }
    // A pair joins a group only when the relation holds in both
    // directions. Union-find keeps the grouping linear in memory.
    fn root_index(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let items = set_items(s);
    // The block may remove objects from the receiver while we visit pairs.
    let _scope = root_scope();
    root_all(&items);
    let mut parent: Vec<usize> = (0..items.len()).collect();
    for (i, &x) in items.iter().enumerate() {
        for (j, &y) in items.iter().enumerate().skip(i + 1) {
            if yield_(th, b, &[x, y])?.truthy() && yield_(th, b, &[y, x])?.truthy() {
                let a = root_index(&mut parent, i);
                let b = root_index(&mut parent, j);
                parent[b] = a;
            }
        }
    }
    let groups = hash_new();
    for (i, &x) in items.iter().enumerate() {
        let key = usz(root_index(&mut parent, i));
        let group = match hash_get(th, groups, key)? {
            Some(group) => group,
            None => {
                let group = set_empty_like(s);
                hash_set(th, groups, key, group)?;
                group
            }
        };
        hash_set(th, set_h(group), x, Value::TRUE)?;
    }
    let subsets: Vec<Value> = hash_pairs(groups).into_iter().map(|p| p.1).collect();
    set_from(th, &subsets)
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
    if is_array(v) {
        return Ok(ary(v).clone());
    }
    let each_entry = intern("each_entry");
    let each = if respond_to(v, each_entry, true) {
        each_entry
    } else if respond_to(v, sym::EACH, true) {
        sym::EACH
    } else {
        return Err(th.arg_error("value must be enumerable"));
    };
    let _scope = root_scope();
    let out = root(ary_new(vec![]));
    iterate(th, v, each, &[], &mut |_, args| {
        ary_push(out, pack_args(args));
        Ok(Value::NIL)
    })?;
    Ok(ary(out).clone())
}
/// Set#subset? & co: the argument must be a Set (ArgumentError "value must be a set")
fn set_arg_set(th: &mut Thread, v: Value) -> R<()> {
    if is_kind(v, Kind::Object) && is_a(v, vm().c.set) {
        return Ok(());
    }
    Err(th.arg_error("value must be a set"))
}

// ---- GC module surface (CRuby gc.c / gc.rb names over jdruby_gc's counters) -------------
mod gc_compact;
mod gc_heap;
mod gc_profile;

/// GC methods implemented in CRuby's gc.rb have named parameters, whereas
/// the methods defined directly by its native GC use anonymous parameters.
pub(crate) fn gc_parameters(m: &RMe, lambda: bool) -> Option<Value> {
    if m.kind != MeKind::Builtin {
        return None;
    }
    let (gc, os) = (vm().c.gc, vm().c.object_space);
    let gc_method = m.owner == gc || m.owner == class_of(gc);
    let os_method = (m.owner == os || m.owner == class_of(os)) && m.orig_name == intern("garbage_collect");
    if !gc_method && !os_method {
        return None;
    }
    let req = if lambda { "req" } else { "opt" };
    let params: &[(&str, &str)] = match sym_str(m.orig_name) {
        "garbage_collect" | "start" => &[("key", "full_mark"), ("key", "immediate_mark"), ("key", "immediate_sweep")],
        "stat_heap" => &[("opt", "heap_name"), ("opt", "hash_or_key")],
        "latest_gc_info" | "stat" => &[("opt", "hash_or_key")],
        "config" => &[("opt", "hash")],
        "stress=" | "measure_total_time=" => &[(req, "flag")],
        "auto_compact=" => &[("req", "")],
        "verify_compaction_references" => &[("rest", "")],
        _ if m.arity == 0 => &[],
        _ => return None,
    };
    let _scope = root_scope();
    let result = root(ary_new(Vec::with_capacity(params.len())));
    for &(kind, name) in params {
        let mut pair = vec![intern(kind)];
        if !name.is_empty() {
            pair.push(intern(name));
        }
        let param = ary_new(pair);
        ary_push(result, if name.is_empty() && kind == "req" { freeze(param) } else { param });
    }
    Some(result)
}

/// GC.stat keys (all Integer, like rb_gc_stat's size_t values).
fn gc_stat_pairs() -> Vec<(&'static str, i64)> {
    let st = jdruby_gc::stats();
    let ms = ((st.measured_mark_ns + st.measured_sweep_ns) / 1_000_000) as i64;
    let count = (st.young_collections + st.full_collections) as i64;
    let pages = st.blocks as i64;
    let live = st.allocated_objects.saturating_sub(st.freed_objects) as i64;
    vec![
        ("count", count),
        ("time", ms),
        ("marking_time", (st.measured_mark_ns / 1_000_000) as i64),
        ("sweeping_time", (st.measured_sweep_ns / 1_000_000) as i64),
        ("heap_allocated_pages", pages),
        ("heap_empty_pages", st.empty_blocks as i64),
        ("heap_allocatable_slots", 0),
        ("heap_available_slots", live),
        ("heap_live_slots", live),
        ("heap_free_slots", 0),
        ("heap_final_slots", 0),
        ("heap_marked_slots", (st.last_marked as i64).min(live)),
        ("heap_eden_pages", pages),
        ("total_allocated_pages", pages),
        ("total_freed_pages", st.released_blocks as i64),
        ("total_allocated_objects", st.allocated_objects as i64),
        ("total_freed_objects", st.freed_objects as i64),
        ("malloc_increase_bytes", st.external_growth as i64),
        ("malloc_increase_bytes_limit", 0),
        ("minor_gc_count", st.young_collections as i64),
        ("major_gc_count", st.full_collections as i64),
        ("compact_count", st.compact_count as i64),
        ("read_barrier_faults", 0),
        ("total_moved_objects", st.moved_objects as i64),
        ("remembered_wb_unprotected_objects", 0),
        ("remembered_wb_unprotected_objects_limit", 0),
        ("old_objects", st.old_objects as i64),
        ("old_objects_limit", 0),
        ("oldmalloc_increase_bytes", st.old_external_growth as i64),
        ("oldmalloc_increase_bytes_limit", 0),
    ]
}
/// Both GC.start and GC.verify_compaction_references are keyword-only.
/// Validate the entire call before beginning a collection.
fn gc_keywords<const N: usize>(th: &mut Thread, args: &[Value], names: [&str; N]) -> R<[Option<Value>; N]> {
    let (args, kw) = kwargs(th, args);
    check_args(th, &args, 0, 0)?;
    let mut options = [None; N];
    if let Some(h) = kw {
        let keys = names.map(intern);
        let mut unknown = Vec::new();
        for (key, value) in hash_pairs(h) {
            if let Some(i) = keys.iter().position(|&name| key == name) {
                options[i] = Some(value);
            } else {
                unknown.push(inspect_str(th, key)?);
            }
        }
        if !unknown.is_empty() {
            let plural = if unknown.len() > 1 { "s" } else { "" };
            return Err(th.arg_error(format!("unknown keyword{plural}: {}", unknown.join(", "))));
        }
    }
    Ok(options)
}

fn gc_start(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let [full, mark, sweep] = gc_keywords(th, a, ["full_mark", "immediate_mark", "immediate_sweep"])?
        .map(|value| value.is_none_or(Value::truthy));
    jdruby_gc::start(full, mark, sweep);
    fin::run_pending(th)?;
    Ok(Value::NIL)
}
fn init_gc_surface(gc: Value) {
    def_s(gc, "start", -1, gc_start);
    def(gc, "garbage_collect", -1, gc_start);
    def_s(gc, "count", 0, |_, _, _, _| { let st = jdruby_gc::stats(); Ok(fix((st.young_collections + st.full_collections) as i64)) });
    def_s(gc, "enable", 0, |_, _, _, _| Ok(bool_v(jdruby_gc::set_disabled(false))));
    def_s(gc, "disable", 0, |_, _, _, _| Ok(bool_v(jdruby_gc::set_disabled(true))));
    def_s(gc, "stress", 0, |_, s, _, _| { let v = ivar_get(s, intern("__stress")); Ok(if v.is_nil() { Value::FALSE } else { v }) });
    def_s(gc, "stress=", 1, |_, s, a, _| {
        ivar_set_raw(s, intern("__stress"), a[0]);
        jdruby_gc::set_stress(a[0].truthy());
        Ok(a[0])
    });
    gc_compact::install(gc);
    def_s(gc, "stat", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        // gcx3: the key Rails reads around every instrumented event, without the heap lock
        if let Some(k) = a.first().copied() {
            if k.is_static_sym() && sym_str(k) == "total_allocated_objects" {
                return Ok(fix(jdruby_gc::total_allocated_objects() as i64));
            }
        }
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
                // the symbol's name without a Ruby String: GC.stat(:key) allocates nothing,
                // as in CRuby (sqlite3 test_step_does_not_allocate_when_done)
                let n = sym_str(k);
                match pairs.iter().find(|p| p.0 == n) {
                    Some(p) => Ok(fix(p.1)),
                    None => Err(th.arg_error(format!("unknown key: {}", n))),
                }
            }
            Some(_) => Err(th.type_error("non-hash or symbol given")),
        }
    });
    def_s(gc, "stat_heap", -1, gc_heap::stat_heap);
    def_s(gc, "config", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        let options = arg(a, 0);
        let implementation = intern("implementation");
        let full_mark = intern("rgengc_allow_full_mark");
        if is_hash(options) {
            // Ruby's gc.rb checks the read-only option using Hash#include?
            // before the native collector reads the hash entries.
            if call_public(th, options, intern("include?"), &[implementation], Value::NIL, false)?.truthy() {
                return Err(th.arg_error("Attempting to set read-only key \"Implementation\""));
            }
            if let Some(value) = hash_get(th, options, full_mark)? {
                jdruby_gc::set_allow_full_mark(value.truthy());
            }
        } else if call_public(th, options, sym::NEQ, &[Value::NIL], Value::NIL, false)?.truthy() {
            return Err(raise_value(th, new_object_kind(vm().c.argument_error, Kind::Exception)));
        }
        let _scope = root_scope();
        let result = root(hash_new());
        hash_set(th, result, full_mark, bool_v(jdruby_gc::allow_full_mark()))?;
        // The default profile uses JDGC's automatic major and promotion
        // policy. CRuby exposes its name as a shared frozen ASCII string.
        hash_set(th, result, implementation, fstring(b"default", ENC_ASCII))?;
        Ok(result)
    });
    gc_profile::install(gc);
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
        let (x, e) = log_operand(th, a[0], "log")?;
        let log_x = x.ln() + e * std::f64::consts::LN_2;
        if a.len() > 1 {
            let (b, be) = log_operand(th, a[1], "log")?;
            return Ok(float_new(log_x / (b.ln() + be * std::f64::consts::LN_2)));
        }
        Ok(float_new(log_x))
    });
    def_mf(m, "log2", 1, |th, _, a, _| { let (x, e) = log_operand(th, a[0], "log2")?; Ok(float_new(x.log2() + e)) });
    def_mf(m, "log10", 1, |th, _, a, _| { let (x, e) = log_operand(th, a[0], "log10")?; Ok(float_new(x.log10() + e * std::f64::consts::LOG10_2)) });
    def_mf(m, "asin", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x.abs() > 1.0 { return Err(domain(th, "asin")); } Ok(float_new(x.asin())) });
    def_mf(m, "acos", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x.abs() > 1.0 { return Err(domain(th, "acos")); } Ok(float_new(x.acos())) });
    def_mf(m, "acosh", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x < 1.0 { return Err(domain(th, "acosh")); } Ok(float_new(x.acosh())) });
    def_mf(m, "atanh", 1, |th, _, a, _| { let x = mf(th, a, 0)?; if x.abs() > 1.0 { return Err(domain(th, "atanh")); } Ok(float_new(x.atanh())) });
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
    // compat11: Process.exit! is a public module function too
    def_mf(p, "abort", -1, |th, _, a, b| { let k = vm().c.kernel; call_blk(th, k, intern("abort"), a, b) });
    def_mf(p, "exit!", -1, |th, _, a, b| { let k = vm().c.kernel; call_blk(th, k, intern("exit!"), a, b) });

    gvar_readonly("$$", |_| Ok(fix(std::process::id() as i64)));
    // ObjectSpace / GC
    let os = c.object_space;
    def_mf(os, "garbage_collect", -1, gc_start);
    def_mf(os, "count_objects", -1, crate::kernel::os_count_objects);
    def_mf(os, "each_object", -1, crate::kernel::os_each_object);
    def_mf(os, "define_finalizer", -1, fin::define);
    def_mf(os, "undefine_finalizer", 1, fin::undefine);
    def_mf(os, "_id2ref", 1, os_id2ref);
    crate::weakmap::init(); // ObjectSpace::WeakMap (weak keys and values)
    // Signal
    let sg = c.signal;
    use crate::sys::SIGNALS as SIGS;
    def_mf(sg, "list", 0, |th, _, _, _| { let h = hash_new(); for &(n, v) in SIGS { hash_set(th, h, str_from(n), fix(v as i64))?; } Ok(h) });
    def_mf(sg, "signame", 1, |th, _, a, _| { let n = expect_int(th, a[0])?; Ok(SIGS.iter().find(|x| x.1 as i64 == n).map_or(Value::NIL, |x| str_from(x.0))) });
    let trap: RFn = |th, _, a, b| {
        check_args(th, a, 1, 2)?;
        // signal.c trap_signm: Integer / Symbol / String (#to_str), "SIG" prefix optional
        let all = |n: &str| SIGS.iter().map(|x| (x.0, x.1 as i64)).find(|x| x.0 == n);
        let (name, num): (String, i64) = if is_integer(a[0]) {
            let n = expect_int(th, a[0])?;
            if !(0..65).contains(&n) {
                return Err(th.arg_error(format!("invalid signal number ({})", n)));
            }
            let nm = SIGS.iter().find(|x| x.1 as i64 == n).map(|x| x.0.to_string()).unwrap_or_else(|| n.to_string());
            (nm, n)
        } else {
            let s = if a[0].is_static_sym() || is_symbol(a[0]) {
                sym_str(a[0]).to_string()
            } else if is_string(a[0]) {
                str_lossy(a[0])
            } else if respond_to(a[0], intern("to_str"), true) {
                let v = call_str(th, a[0], "to_str", &[])?;
                str_lossy(expect_str(th, v)?)
            } else {
                return Err(th.arg_error(format!("bad signal type {}", class_name(obj_class(a[0])))));
            };
            if s.starts_with('-') {
                return Err(th.arg_error(format!("negative signal name: {}", s)));
            }
            let n = s.strip_prefix("SIG").unwrap_or(&s).to_string();
            match all(&n) {
                Some((nm, v)) => (nm.to_string(), v),
                None => return Err(th.arg_error(format!("unsupported signal 'SIG{}'", n))),
            }
        };
        if matches!(num, 9 | 19) {
            return Err(crate::exception::raise_errno_at(th, 22, "", &format!("SIG{}", name)));
        }
        if matches!(num, 4 | 7 | 8 | 11 | 26) {
            return Err(th.arg_error(format!("can't trap reserved signal: SIG{}", name)));
        }
        // signal.c trap_handler: command strings normalised, nil ignores
        let new = if a.len() > 1 { a[1] } else { b };
        let cmd = if new.is_static_sym() || is_symbol(new) { Some(sym_str(new).to_string()) } else if is_string(new) { Some(str_lossy(new)) } else { None };
        let stored = match cmd.as_deref() {
            Some("SIG_IGN" | "IGNORE" | "") => str_from("IGNORE"),
            Some("SIG_DFL" | "DEFAULT") => str_from("DEFAULT"),
            Some("SYSTEM_DEFAULT") => str_from("SYSTEM_DEFAULT"),
            Some("EXIT") => str_from("EXIT"),
            Some(_) => new,
            None => new,
        };
        let store = { let h = ivar_get(vm().c.signal, intern("__traps")); if is_hash(h) { h } else { let h = hash_new(); ivar_set_raw(vm().c.signal, intern("__traps"), h); h } };
        let key = str_from(&name);
        let initial = match num {
            0 => Value::NIL,
            1 | 2 | 3 | 10 | 12 | 14 | 15 | 17 => str_from("DEFAULT"),
            6 | 13 | 31 => Value::NIL,
            _ => str_from("SYSTEM_DEFAULT"),
        };
        // a disposition inherited as SIG_IGN (nohup, setsid shells) is reported as
        // "IGNORE", as CRuby's trap returns the OS old handler (compat5)
        let initial = if !initial.is_nil() && unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            libc::sigaction(num as i32, std::ptr::null(), &mut old) == 0 && old.sa_sigaction == libc::SIG_IGN
        } { str_from("IGNORE") } else { initial };
        let old = match hash_get(th, store, key)? {
            Some(v) => v,
            None => initial,
        };
        hash_set(th, store, key, stored)?;
        // aliases share the number (CLD/CHLD, IOT/ABRT, POLL/IO)
        for &(n2, v2) in SIGS {
            if v2 as i64 == num && n2 != name {
                hash_set(th, store, str_from(n2), stored)?;
            }
        }
        if num == 0 {
            // trap(:EXIT): runs at exit before the at_exit handlers
            if !ivar_get(vm().c.signal, intern("__exit_hook")).truthy() {
                let pr = native_proc(|th, _, _, _| call_str(th, vm().c.signal, "__jd_run_trap", &[fix(0)]), Value::NIL, 0, false);
                crate::kernel::pin_at_exit(pr);
                ivar_set_raw(vm().c.signal, intern("__exit_hook"), Value::TRUE);
            }
        } else {
            os_trap(th, num as i32, if stored.is_nil() { str_from("IGNORE") } else { stored })?;
        }
        Ok(old)
    };
    def_mf(sg, "trap", -1, trap);
    def_mf(vm().c.kernel, "trap", -1, trap);
    // used by lib/jdruby/signals.rb (the trap dispatcher thread)
    def_s(sg, "__jd_sigpipe", 0, |_, _, _, _| Ok(fix(SIG_RFD.load(std::sync::atomic::Ordering::Relaxed) as i64)));
    // the dispatcher thread hands the signal to the main thread, which runs the handler
    def_s(sg, "__jd_queue_main", 1, |th, _, a, _| {
        let n = crate::io::io_int(th, a[0])?;
        jdruby_runtime::sched::sched_queue_main_trap(n);
        Ok(Value::NIL)
    });
    unsafe {
        jdruby_runtime::sched::TRAP_HOOK = Some(|th, n| {
            let sg = vm().c.signal;
            call(th, sg, intern("__jd_run_trap"), &[fix(n as i64)]).map(|_| ())
        });
    }
    def_s(sg, "__jd_run_trap", 1, |th, _, a, _| {
        let n = expect_int(th, a[0])?;
        let traps = ivar_get(vm().c.signal, intern("__traps"));
        let mut h = Value::NIL;
        if is_hash(traps) {
            let name = SIGS.iter().find(|x| x.1 as i64 == n).map(|x| x.0).unwrap_or("");
            for k in [str_from(name), str_from(n.to_string())] {
                if let Some(v) = hash_get(th, traps, k)? {
                    h = v;
                }
            }
        }
        if is_proc(h) {
            call_proc(th, h, &[fix(n)], Value::NIL)?;
        } else if is_string(h) && str_lossy(h) == "EXIT" {
            let e = call(th, vm().c.system_exit, sym::NEW, &[])?;
            return Err(raise_value(th, e));
        } else if !h.is_nil() && !is_string(h) {
            call(th, h, intern("call"), &[fix(n)])?;
        }
        Ok(Value::NIL)
    });
    def_s(sg, "__jd_hide_thread", 1, |_, _, a, _| {
        let all = ivar_get(vm().c.thread, intern("__all"));
        if is_array(all) {
            let keep: Vec<Value> = ary_ref(all).iter().copied().filter(|&t| t != a[0]).collect();
            ary_replace(all, keep);
        }
        Ok(Value::NIL)
    });
    init_gc_surface(c.gc);
    crate::weakmap::init_weak_key_map(os);
    // Keep the process's original bytes in the snapshot. Encoding.default_internal
    // can change independently of the locale at any point during execution.
    let env = hash_new();
    let th = main_thread();
    for (k, v) in std::env::vars_os() {
        use std::os::unix::ffi::OsStringExt;
        let _ = hash_set(th, env, freeze(str_from_vec(k.into_vec(), ENC_UTF8)), freeze(str_from_vec(v.into_vec(), ENC_UTF8)));
    }
    let esc = singleton_class_of(env).unwrap();
    def(esc, "[]=", 2, |th, s, a, _| {
        let _g = root_scope();
        let key = root(env_key(th, a[0])?);
        env_store(th, s, key, a[1])
    });
    def_alias(esc, "store", "[]=");
    def(esc, "rehash", 0, |_, _, _, _| Ok(Value::NIL));
    def(esc, "delete", 1, |th, s, a, b| {
        let _g = root_scope();
        let key = root(env_key(th, a[0])?);
        match env_remove(th, s, key)? {
            Some(v) => env_string(th, v),
            None if b.truthy() => yield1(th, b, key),
            None => Ok(Value::NIL),
        }
    });
    def(esc, "merge!", -1, |th, s, a, b| env_update(th, s, a, b, false));
    def_alias(esc, "update", "merge!");
    def(esc, "replace", 1, |th, s, a, _| env_update(th, s, a, Value::NIL, true));
    def(esc, "shift", 0, |th, s, _, _| {
        let Some((k, v)) = hash_pairs(s).first().copied() else { return Ok(Value::NIL) };
        let _g = root_scope();
        let key = root(env_string(th, k)?);
        let value = root(env_string(th, v)?);
        env_remove(th, s, k)?;
        Ok(ary_new(vec![key, value]))
    });
    for m in ["each_pair", "each_key", "each_value", "keys", "values", "to_a"] {
        def(esc, m, 0, |th, s, a, b| {
            let me = rme(frame_me(th.frame()));
            let name = if me.orig_name.is_nil() { me.name } else { me.orig_name };
            if b.is_nil() && sym_str(name).starts_with("each") {
                return crate::util::enum_for(th, s, sym_str(name), a);
            }
            let _g = root_scope();
            let h = root(env_snapshot(th, s)?);
            let result = call_blk(th, h, name, a, b)?;
            Ok(if result == h { s } else { result })
        });
    }
    def_alias(esc, "each", "each_pair");
    // Apply deletions after the block, leaving the original byte values intact.
    for (m, ar) in [("clear", 0), ("delete_if", 0), ("reject!", 0), ("select!", 0), ("filter!", 0), ("keep_if", 0)] {
        def(esc, m, ar, |th, s, a, b| {
            let me = rme(frame_me(th.frame()));
            let name = if me.orig_name.is_nil() { me.name } else { me.orig_name };
            // blockless iterators: an Enumerator over ENV itself (one over the copy would
            // change only the copy; ruby/spec env delete_if/select! "through enumerator")
            if b.is_nil() && matches!(sym_str(name), "delete_if" | "reject!" | "select!" | "filter!" | "keep_if") {
                return crate::util::enum_for(th, s, sym_str(name), a);
            }
            let _g = root_scope();
            let h = root({ let h = hash_new(); hash_copy_into(h, s); h });
            let r = call_blk(th, h, name, a, b)?;
            for (k, _) in hash_pairs(s) {
                if hash_get(th, h, k)?.is_none() {
                    env_remove(th, s, k)?;
                }
            }
            Ok(if r == h { s } else { r })
        });
    }
    // compat10: names and values convert with #to_str (env_name / rb_check_string_type)
    // before the Hash lookup; ENV can't be duplicated (env_dup / env_clone)
    for m in ["[]", "fetch", "assoc", "include?", "key?", "has_key?", "member?", "values_at", "slice"] {
        def(esc, m, -1, |th, s, a, b| {
            let me = rme(frame_me(th.frame()));
            let name = if me.orig_name.is_nil() { me.name } else { me.orig_name };
            let many = matches!(sym_str(name), "values_at" | "slice");
            let _g = root_scope();
            let mut args = a.to_vec();
            let n = if many { args.len() } else { args.len().min(1) };
            for x in args.iter_mut().take(n) {
                *x = root(env_key(th, *x)?);
            }
            if matches!(sym_str(name), "[]" | "fetch") && args.len() == 1 {
                if let Some(v) = hash_get(th, s, args[0])? {
                    return env_string(th, v);
                }
            }
            if sym_str(name) == "slice" {
                // the result keys are the given objects (env_slice)
                let out = hash_new();
                for (i, &k) in args.iter().enumerate() {
                    if let Some(v) = hash_get(th, s, k)? {
                        let v = env_string(th, v)?;
                        hash_set(th, out, a[i], v)?;
                    }
                }
                return Ok(out);
            }
            let hm = find_method(vm().c.hash, name).unwrap();
            invoke(th, s, hm, &args, b, false)
        });
    }
    def(esc, "key", 1, |th, s, a, _| {
        let v = if is_string(a[0]) { a[0] } else { expect_str(th, a[0])? };
        let hm = find_method(vm().c.hash, intern("key")).unwrap();
        invoke(th, s, hm, &[v], Value::NIL, false)
    });
    for m in ["rassoc", "value?", "has_value?"] {
        def(esc, m, 1, |th, s, a, _| {
            let me = rme(frame_me(th.frame()));
            let name = if me.orig_name.is_nil() { me.name } else { me.orig_name };
            let v = if is_string(a[0]) { a[0] } else if respond_to(a[0], intern("to_str"), true) { expect_str(th, a[0])? } else { return Ok(Value::NIL) };
            let hm = find_method(vm().c.hash, name).unwrap();
            invoke(th, s, hm, &[v], Value::NIL, false)
        });
    }
    def(esc, "dup", 0, |th, _, _, _| Err(th.type_error("Cannot dup ENV, use ENV.to_h to get a copy of ENV as a hash")));
    def(esc, "clone", -1, |th, _, a, _| {
        let (_, kw) = kwargs(th, a);
        if let Some(kw) = kw {
            for (k, v) in hash_pairs(kw) {
                if sym_str(k) != "freeze" {
                    let ks = inspect_str(th, k)?;
                    return Err(th.arg_error(format!("unknown keyword: {}", ks)));
                }
                if !(v.is_nil() || v == Value::TRUE || v == Value::FALSE) {
                    return Err(th.arg_error(format!("unexpected value for freeze: {}", class_name(obj_class(v)))));
                }
            }
        }
        Err(th.type_error("Cannot clone ENV, use ENV.to_h to get a copy of ENV as a hash"))
    });
    def(esc, "inspect", 0, |th, s, _, _| crate::hash::hash_inspect(th, s));
    def(esc, "to_s", 0, |_, _, _, _| Ok(str_from("ENV")));
    def(esc, "to_h", 0, |th, s, _, b| {
        let _g = root_scope();
        let h = root(env_snapshot(th, s)?);
        if b.truthy() {
            return call_blk(th, h, intern("to_h"), &[], b);
        }
        Ok(h)
    });
    // a copy, as CRuby (Bundler.with_env: backup = ENV.to_hash; ENV.replace(env) ... restore)
    def(esc, "to_hash", 0, |th, s, _, _| env_snapshot(th, s));
    const_set(c.object, intern("ENV"), env);
    // ARGV / program globals
    let argv = ary_collect(args.iter().map(|a| str_from(a)));
    const_set(c.object, intern("ARGV"), argv);
    gvar_define("$*", argv, None, None);
    let prog = freeze(str_from(vm().args.first().cloned().unwrap_or_else(|| "-".into())));
    ivar_set_raw(c.process, intern("__argv0"), prog);
    gvar_define("$0", prog, None, Some(|th, v| {
        let title = crate::process::set_title(th, v)?;
        let name = if is_frozen(title) && obj_class(title) == vm().c.string {
            title
        } else {
            freeze(str_from_vec(str_bytes(title).to_vec(), str_enc(title)))
        };
        gstore("$0", name);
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
        crate::kernel::update_unused_block_warnings();
        Ok(())
    }));
    gvar_alias(intern("$-v"), intern("$VERBOSE"));
    gvar_alias(intern("$-w"), intern("$VERBOSE"));
    let default_rs = freeze(str_from("\n"));
    gvar_define("$%default_rs", default_rs, None, None);
    gvar_define("$/", default_rs, None, Some(|th, v| str_global_set(th, v, "$/", "$/", true)));
    gvar_define("$-0", Value::NIL, Some(|_| Ok(gvar_raw("$/"))), Some(|th, v| str_global_set(th, v, "$-0", "$/", true)));
    // RubyGems uses this marker to locate the default search path. The
    // site directory and everything following it are prelude entries.
    // -I, RUBYLIB and explicitly supplied JDRUBY_LIB paths precede them.
    let mut prelude = false;
    let paths = default_load_path().into_iter().map(|path| {
        prelude |= path.ends_with("/lib/jdruby/site");
        let entry = str_from(path);
        if prelude {
            ivar_set_raw(entry, intern("@gem_prelude_index"), Value::TRUE);
        }
        entry
    });
    gvar_define("$LOAD_PATH", ary_collect(paths), None, None);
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
    gvar_define("$-i", Value::NIL, Some(|th| {
        match const_get_own(vm().c.object, intern("ARGF")) {
            Some(argf) => call_str(th, argf, "inplace_mode", &[]),
            None => Ok(Value::NIL),
        }
    }), Some(|th, value| {
        let argf = jdruby_runtime::entry::const_get_in(th, vm().c.object, intern("ARGF"), false)?;
        call_str(th, argf, "inplace_mode=", &[value])?;
        Ok(())
    }));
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
    for (n, v) in [("RUBY_VERSION", "4.0.9"), ("RUBY_PLATFORM", "x86_64-linux"), ("RUBY_ENGINE", "ruby"), ("RUBY_RELEASE_DATE", "2026-10-23"), ("RUBY_COPYRIGHT", "jdruby - Copyright (C) 2026"), ("RUBY_DESCRIPTION", "jdruby 0.1.0 (ruby 4.0.9 compatible) [x86_64-linux]"), ("RUBY_ENGINE_VERSION", "4.0.9"), ("RUBY_REVISION", "jdruby"), ("JDRUBY_VERSION", "0.1.0")] {
        const_set(o, intern(n), freeze(str_from(v)));
    }
    const_set(o, intern("RUBY_PATCHLEVEL"), Value::fixnum(0));
    // Ruby 4.0: module Ruby holds the same objects as the RUBY_* constants (Ruby::VERSION ...)
    let rm = define_module("Ruby");
    for n in ["VERSION", "PLATFORM", "ENGINE", "RELEASE_DATE", "COPYRIGHT", "DESCRIPTION", "ENGINE_VERSION", "REVISION", "PATCHLEVEL"] {
        if let Some(v) = const_get_own(o, intern(&format!("RUBY_{n}"))) {
            const_set(rm, intern(n), v);
        }
    }
    // Module#const_added default (private no-op, so `super` from an override works)
    def_private(c.module, "const_added", 1, |_, _, _, _| Ok(Value::NIL));
    // Set
    let set = c.set;
    include_module(main_thread(), set, c.enumerable).ok();
    def_private(set, "initialize", -1, |th, s, a, b| {
        check_args(th, a, 0, 1)?;
        let h = set_h(s);
        if let Some(&src) = a.first() {
            if !src.is_nil() {
                let _scope = root_scope();
                let items = set_arg_items(th, src)?;
                root_all(&items);
                for x in items {
                    let x = if b.truthy() { yield1(th, b, x)? } else { x };
                    hash_set(th, h, x, Value::TRUE)?;
                }
            }
        }
        Ok(Value::NIL)
    });
    def_private(set, "initialize_copy", 1, |th, s, a, _| {
        if s == a[0] { return Ok(s); }
        check_frozen(th, s)?;
        if obj_class(s) != obj_class(a[0]) { return Err(th.type_error("initialize_copy should take same class object")); }
        let h = hash_new();
        hash_copy_into(h, set_h(a[0]));
        ivar_set_raw(s, intern("__h"), h);
        Ok(s)
    });
    def_s(set, "[]", -1, |th, c, a, _| set_new_with(th, c, a));
    for (n, ar, f) in [
        ("select!", 0, (|th: &mut Thread, s: Value, _a: &[Value], b: Value| set_filter(th, s, b, true, true)) as RFn),
        ("filter!", 0, |th, s, _, b| set_filter(th, s, b, true, true)),
        ("keep_if", 0, |th, s, _, b| set_filter(th, s, b, true, false)),
        ("reject!", 0, |th, s, _, b| set_filter(th, s, b, false, true)),
        ("delete_if", 0, |th, s, _, b| set_filter(th, s, b, false, false)),
        ("collect!", 0, |th, s, _, b| { need_block!(th, b, s, "collect!", &[]); check_frozen(th, s)?; let items = ary_collect(set_items(s).into_iter()); let h = set_h(s); let out = ary_new(vec![]); for x in ary_ref(items).clone() { let v = yield1(th, b, x)?; ary_push(out, v); } hash_clear(h); for v in ary_ref(out).clone() { hash_set(th, h, v, Value::TRUE)?; } Ok(s) }),
        ("subtract", 1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); for x in set_arg_items(th, a[0])? { hash_delete(th, h, x)?; } Ok(s) }),
        ("classify", 0, set_classify),
        ("divide", 0, set_divide),
        ("flatten", 0, |th, s, _, _| {
            // depth-first; a Set reached again on the current path is recursive (CRuby)
            fn walk(th: &mut Thread, oh: Value, s: Value, path: &mut Vec<Value>) -> R<()> {
                check_native_stack(th)?;
                if path.contains(&s) {
                    return Err(th.arg_error("tried to flatten recursive Set"));
                }
                path.push(s);
                let _scope = root_scope();
                let items = set_items(s);
                root_all(&items);
                for x in items {
                    if is_kind(x, Kind::Object) && is_a(x, vm().c.set) {
                        walk(th, oh, x, path)?;
                    } else {
                        hash_set(th, oh, x, Value::TRUE)?;
                    }
                }
                path.pop();
                Ok(())
            }
            let out = set_from(th, &[])?;
            let oh = set_h(out);
            if call_str(th, set_h(s), "compare_by_identity?", &[])?.truthy() {
                call_str(th, oh, "compare_by_identity", &[])?;
            }
            walk(th, oh, s, &mut vec![])?;
            Ok(out)
        }),
        ("flatten!", 0, |th, s, _, _| {
            if !set_items(s).iter().any(|&x| is_kind(x, Kind::Object) && is_a(x, vm().c.set)) {
                return Ok(Value::NIL);
            }
            let f = call_str(th, s, "flatten", &[])?;
            call_str(th, s, "replace", &[f])?;
            Ok(s)
        }),
        ("join", -1, |th, s, a, _| { let arr = ary_collect(set_items(s).into_iter()); call_str(th, arr, "join", a) }),
        ("compare_by_identity", 0, |th, s, _, _| { check_frozen(th, s)?; let h = set_h(s); call_str(th, h, "compare_by_identity", &[])?; Ok(s) }),
        ("compare_by_identity?", 0, |th, s, _, _| { let h = set_h(s); call_str(th, h, "compare_by_identity?", &[]) }),
        ("filter_map", 0, |th, s, _, b| { need_block!(th, b, s, "filter_map", &[]); let out = ary_new(vec![]); for x in set_items(s) { let v = yield1(th, b, x)?; if v.truthy() { ary_push(out, v); } } Ok(out) }),
        ("min", -1, |th, s, a, b| { let arr = ary_collect(set_items(s).into_iter()); call_blk(th, arr, intern("min"), a, b) }),
        ("max", -1, |th, s, a, b| { let arr = ary_collect(set_items(s).into_iter()); call_blk(th, arr, intern("max"), a, b) }),
        ("sort", 0, |th, s, _, b| { let arr = ary_collect(set_items(s).into_iter()); call_blk(th, arr, intern("sort"), &[], b) }),
        ("first", -1, |th, s, a, _| { let arr = ary_collect(set_items(s).into_iter()); call_str(th, arr, "first", a) }),
        ("reset", 0, |th, s, _, _| { let h = set_h(s); call_str(th, h, "rehash", &[])?; Ok(s) }),
        ("add", 1, (|th: &mut Thread, s: Value, a: &[Value], _b: Value| { check_frozen(th, s)?; let h = set_h(s); hash_set(th, h, a[0], Value::TRUE)?; Ok(s) }) as RFn),
        ("<<", 1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); hash_set(th, h, a[0], Value::TRUE)?; Ok(s) }),
        ("add?", 1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); if hash_get(th, h, a[0])?.is_some() { return Ok(Value::NIL); } hash_set(th, h, a[0], Value::TRUE)?; Ok(s) }),
        ("delete", 1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); hash_delete(th, h, a[0])?; Ok(s) }),
        ("delete?", 1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); Ok(if hash_delete(th, h, a[0])?.is_some() { s } else { Value::NIL }) }),
        ("include?", 1, |th, s, a, _| { let h = set_h(s); Ok(bool_v(hash_get(th, h, a[0])?.is_some())) }),
        ("member?", 1, |th, s, a, _| { let h = set_h(s); Ok(bool_v(hash_get(th, h, a[0])?.is_some())) }),
        ("===", 1, |th, s, a, _| { let h = set_h(s); Ok(bool_v(hash_get(th, h, a[0])?.is_some())) }),
        ("size", 0, |_, s, _, _| Ok(usz(hash_len(set_h(s))))),
        ("length", 0, |_, s, _, _| Ok(usz(hash_len(set_h(s))))),
        ("count", -1, |th, s, a, b| { if a.is_empty() && b.is_nil() { return Ok(usz(hash_len(set_h(s)))); } let m = find_method(vm().c.enumerable, intern("count")).unwrap(); invoke(th, s, m, a, b, false) }),
        ("empty?", 0, |_, s, _, _| Ok(bool_v(hash_len(set_h(s)) == 0))),
        ("each", 0, |th, s, _, b| {
            need_block!(th, b, s, "each", &[]);
            hash_each(th, set_h(s), |th, x, _| yield1(th, b, x).map(|_| ()))?;
            Ok(s)
        }),
        ("to_a", 0, |_, s, _, _| Ok(ary_new(set_items(s)))),
        ("to_set", 0, |_, s, _, _| Ok(s)),
        ("|", 1, |th, s, a, _| set_binary(th, s, a[0], '|')),
        ("merge", -1, |th, s, a, _| { check_frozen(th, s)?; let h = set_h(s); for &o in a { for x in set_arg_items(th, o)? { hash_set(th, h, x, Value::TRUE)?; } } Ok(s) }),
        ("&", 1, |th, s, a, _| set_binary(th, s, a[0], '&')),
        ("-", 1, |th, s, a, _| set_binary(th, s, a[0], '-')),
        ("subset?", 1, |th, s, a, _| { set_arg_set(th, a[0])?; let oh = set_h(a[0]); for x in set_items(s) { if hash_get(th, oh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("intersect?", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let sh = set_h(s); for x in items { if hash_get(th, sh, x)?.is_some() { return Ok(Value::TRUE); } } Ok(Value::FALSE) }),
        ("disjoint?", 1, |th, s, a, _| { let items = set_arg_items(th, a[0])?; let sh = set_h(s); for x in items { if hash_get(th, sh, x)?.is_some() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("<", 1, |th, s, a, _| { let le = call_str(th, s, "<=", a)?; Ok(bool_v(le.truthy() && hash_len(set_h(s)) < hash_len(set_h(a[0])))) }),
        ("proper_subset?", 1, |th, s, a, _| { set_arg_set(th, a[0])?; let le = call_str(th, s, "<=", a)?; Ok(bool_v(le.truthy() && hash_len(set_h(s)) < hash_len(set_h(a[0])))) }),
        (">", 1, |th, s, a, _| { let ge = call_str(th, a[0], "<=", &[s])?; Ok(bool_v(ge.truthy() && hash_len(set_h(s)) > hash_len(set_h(a[0])))) }),
        ("proper_superset?", 1, |th, s, a, _| { set_arg_set(th, a[0])?; let ge = call_str(th, a[0], "<=", &[s])?; Ok(bool_v(ge.truthy() && hash_len(set_h(s)) > hash_len(set_h(a[0])))) }),
        ("<=>", 1, |th, s, a, _| { if !is_a(a[0], vm().c.set) { return Ok(Value::NIL); } let le = call_str(th, s, "<=", a)?.truthy(); let ge = call_str(th, a[0], "<=", &[s])?.truthy(); Ok(match (le, ge) { (true, true) => fix(0), (true, false) => fix(-1), (false, true) => fix(1), _ => Value::NIL }) }),
        ("<=", 1, |th, s, a, _| { let oh = set_h(a[0]); for x in set_items(s) { if hash_get(th, oh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("^", 1, |th, s, a, _| set_binary(th, s, a[0], '^')),
        ("superset?", 1, |th, s, a, _| { set_arg_set(th, a[0])?; let sh = set_h(s); for x in set_items(a[0]) { if hash_get(th, sh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        (">=", 1, |th, s, a, _| { let sh = set_h(s); for x in set_items(a[0]) { if hash_get(th, sh, x)?.is_none() { return Ok(Value::FALSE); } } Ok(Value::TRUE) }),
        ("==", 1, |th, s, a, _| {
            let other = a[0];
            if s == other { return Ok(Value::TRUE); }
            if !is_a(other, vm().c.set) { return Ok(Value::FALSE); }
            let (left, right) = (set_h(s), set_h(other));
            if hash_len(left) == 0 && hash_len(right) == 0 { return Ok(Value::TRUE); }
            if rhash(left).h.cmp_id != rhash(right).h.cmp_id { return Ok(Value::FALSE); }
            call(th, left, sym::EQ, &[right])
        }),
        ("hash", 0, |th, s, _, _| {
            let h = recursive_hash(s, || {
                let mut h: u64 = 7;
                for x in set_items(s) { h = h.wrapping_add(key_hash(th, x, false)?); }
                Ok(h)
            })?;
            Ok(Value::fixnum((h >> 2) as i64))
        }),
        ("eql?", 1, |th, s, a, b| call_blk(th, s, sym::EQ, a, b)),
        ("inspect", 0, |th, s, _, _| with_recursion_guard(th, s, "Set[...]", |th| {
            let mut parts = vec![];
            for x in set_items(s) { parts.push(inspect_str(th, x)?); }
            Ok(str_from(format!("Set[{}]", parts.join(", "))))
        })),
        ("to_s", 0, |th, s, _, _| call(th, s, sym::INSPECT, &[])),
        ("clear", 0, |th, s, _, _| { check_frozen(th, s)?; hash_clear(set_h(s)); Ok(s) }),
        ("replace", 1, set_replace),
        ("freeze", 0, |_, s, _, _| { freeze(set_h(s)); Ok(freeze(s)) }),
    ] {
        def(set, n, ar, f);
    }
    // the aliases of CRuby 4.0's core Set (Set.instance_method(:<<) == instance_method(:add))
    for (new, old) in [("<<", "add"), ("===", "include?"), (">=", "superset?"), ("<=", "subset?"), ("eql?", "=="), ("+", "|"), ("<", "proper_subset?"), ("length", "size"), (">", "proper_superset?"), ("union", "|"), ("intersection", "&"), ("difference", "-"), ("to_s", "inspect"), ("map!", "collect!"), ("filter!", "select!"), ("member?", "include?")] {
        let _ = alias_method(main_thread(), set, intern(new), intern(old));
    }
    vm().builtin_features.insert("set".into(), |_| Ok(()));
    // Core classes written in Ruby (lib/jdruby/*.rb), loaded on first use.
    let th = main_thread();
    let _ = call(th, c.object, intern("autoload"), &[intern("Pathname"), str_from("jdruby/pathname")]);
    let _ = call(th, c.object, intern("autoload"), &[intern("ARGF"), str_from("jdruby/argf")]);
    let _ = call(th, c.object, intern("autoload"), &[intern("Ractor"), str_from("jdruby/ractor")]);
    // The native Ractor constructor enables these checks before scheduling
    // the first worker and invalidates old constant caches once.
    let _ = jdruby_runtime::vm::RACTOR_ISO_HOOK.set(|th, kind, base, name, v| {
        let r = const_get_own(vm().c.object, intern("Ractor")).unwrap_or(Value::NIL);
        if r.is_nil() {
            return Ok(());
        }
        call(th, r, intern("__jd_iso_check"), &[Value::fixnum(kind as i64), base, name, v]).map(|_| ())
    });
    let _ = RACTOR_GV_HOOK.set(|th, name| {
        let r = const_get_own(vm().c.object, intern("Ractor")).unwrap_or(Value::NIL);
        if r.is_nil() {
            return Ok(());
        }
        call(th, r, intern("__jd_gv_check"), &[name]).map(|_| ())
    });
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
    // (a module function: Kernel.__dir__ is public, compat12)
    def_mf(c.kernel, "__dir__", 0, |th, _, _, _| {
        let (f, _) = current_location(th);
        if f == "-" || f.starts_with('(') {
            return Ok(Value::NIL);
        }
        let p = std::path::Path::new(&f);
        let full = if p.exists() { std::path::PathBuf::from(canon(p)) } else { p.to_path_buf() };
        // compat11: File.dirname semantics ("-e" / "foo.rb" -> ".")
        Ok(str_from(&full.parent().map(|d| d.to_string_lossy().into_owned()).filter(|d| !d.is_empty()).unwrap_or_else(|| ".".into())))
    });
    // the syslog gem's C extension (lib/syslog.rb requires 'syslog_ext'): natives here,
    // the Syslog module in lib/jdruby/syslog_ext.rb
    vm().builtin_features.insert("syslog_ext".into(), |th| {
        let m = define_module("JDSyslog");
        def_s(m, "openlog", 3, |th, _, a, _| {
            let id = std::ffi::CString::new(expect_string(th, a[0])?.replace('\0', "")).unwrap();
            let (o, f) = (crate::io::io_int(th, a[1])?, crate::io::io_int(th, a[2])?);
            // openlog keeps the pointer: the ident lives until the next openlog
            static mut IDENT: Option<std::ffi::CString> = None;
            unsafe {
                libc::openlog(id.as_ptr(), o, f);
                *(&raw mut IDENT) = Some(id);
            }
            Ok(Value::NIL)
        });
        def_s(m, "syslog", 2, |th, _, a, _| {
            let pri = crate::io::io_int(th, a[0])?;
            let msg = std::ffi::CString::new(expect_string(th, a[1])?.replace('\0', "")).unwrap();
            unsafe { libc::syslog(pri, c"%s".as_ptr(), msg.as_ptr()) };
            Ok(Value::NIL)
        });
        def_s(m, "closelog", 0, |_, _, _, _| { unsafe { libc::closelog() }; Ok(Value::NIL) });
        def_s(m, "setlogmask", 1, |th, _, a, _| { let v = crate::io::io_int(th, a[0])?; Ok(fix(unsafe { libc::setlogmask(v) } as i64)) });
        call(th, vm().c.kernel, intern("require"), &[str_from("jdruby/syslog_ext")])?;
        Ok(())
    });
    for f in ["enumerator", "rational", "complex", "thread", "fiber", "ruby2_keywords", "stringio_dummy"] {
        vm().builtin_features.insert(f.into(), |_| Ok(()));
    }
}

// ---- OS signal delivery for Signal.trap ----------------------------------------------------
static SIG_RFD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static SIG_WFD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
/// The OS handler: async-signal-safe, it only writes the signal number to the self-pipe
/// read by lib/jdruby/signals.rb.
extern "C" fn jd_trap_handler(sig: libc::c_int) {
    unsafe {
        let e = *libc::__errno_location();
        let fd = SIG_WFD.load(std::sync::atomic::Ordering::Relaxed);
        if fd >= 0 {
            let b = [sig as u8];
            let _ = libc::write(fd, b.as_ptr() as *const libc::c_void, 1);
        }
        *libc::__errno_location() = e;
    }
}
/// In a forked child: the dispatcher thread did not survive the fork (sched_after_fork)
/// and the self-pipe is shared with the parent, so give the child its own pipe and
/// dispatcher (trap handlers keep working there: Process.wait specs, Puma workers).
pub fn signals_after_fork(th: &mut Thread) -> R<()> {
    use std::sync::atomic::Ordering::Relaxed;
    if SIG_WFD.load(Relaxed) < 0 {
        return Ok(());
    }
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Ok(());
    }
    unsafe { libc::fcntl(fds[1], libc::F_SETFL, libc::fcntl(fds[1], libc::F_GETFL) | libc::O_NONBLOCK) };
    let (r, w) = (SIG_RFD.swap(fds[0], Relaxed), SIG_WFD.swap(fds[1], Relaxed));
    unsafe {
        libc::close(r);
        libc::close(w);
    }
    let jd = const_get_own(vm().c.object, intern("JDRuby"));
    if let Some(m) = jd.and_then(|m| const_get_own(m, intern("SignalDispatch"))) {
        call(th, m, intern("start"), &[])?;
    }
    Ok(())
}
/// Installs the OS disposition for `sig` after Signal.trap(sig, handler): a proc (or a
/// command string other than IGNORE/DEFAULT) is delivered through the dispatcher thread;
/// "IGNORE"/"SIG_IGN"/"" ignores; "DEFAULT"/"SIG_DFL"/"SYSTEM_DEFAULT"/nil restores.
fn os_trap(th: &mut Thread, sig: i32, h: Value) -> R<()> {
    // the runtime owns SEGV/BUS; ILL/FPE/VTALRM stay as they are
    if matches!(sig, 4 | 7 | 8 | 11 | 26) {
        return Ok(());
    }
    let cmd = if is_string(h) { Some(str_lossy(h)) } else { None };
    let disp = match cmd.as_deref() {
        _ if h.is_nil() => libc::SIG_DFL,
        Some("IGNORE" | "SIG_IGN" | "") => libc::SIG_IGN,
        Some("DEFAULT" | "SIG_DFL" | "SYSTEM_DEFAULT") => libc::SIG_DFL,
        _ => {
            if SIG_WFD.load(std::sync::atomic::Ordering::Relaxed) < 0 {
                let mut fds = [0 as libc::c_int; 2];
                if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                    return Err(crate::exception::raise_errno_code(th, unsafe { *libc::__errno_location() }, "pipe"));
                }
                // the handler must never block; the reader waits through the scheduler
                unsafe { libc::fcntl(fds[1], libc::F_SETFL, libc::fcntl(fds[1], libc::F_GETFL) | libc::O_NONBLOCK) };
                SIG_RFD.store(fds[0], std::sync::atomic::Ordering::Relaxed);
                SIG_WFD.store(fds[1], std::sync::atomic::Ordering::Relaxed);
                call(th, vm().c.kernel, intern("require"), &[str_from("jdruby/signals")])?;
            }
            jd_trap_handler as usize
        }
    };
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = disp;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(sig, &sa, std::ptr::null_mut());
    }
    Ok(())
}
fn env_key(th: &mut Thread, v: Value) -> R {
    let key = expect_str(th, v)?;
    if str_bytes(key).contains(&0) {
        return Err(th.arg_error("bad environment variable name: contains null byte"));
    }
    if str_enc(key) == ENC_UTF8 || str_bytes(key).is_ascii() {
        return Ok(key);
    }
    Ok(str_from_vec(str_bytes(key).to_vec(), ENC_UTF8))
}
fn env_string(th: &mut Thread, v: Value) -> R {
    if crate::string::DEF_INT.load(std::sync::atomic::Ordering::Relaxed) == u64::MAX {
        return Ok(v);
    }
    Ok(freeze(crate::io::external_name(th, str_bytes(v).to_vec(), ENC_UTF8)?))
}
fn env_snapshot(th: &mut Thread, env: Value) -> R {
    let _g = root_scope();
    let h = root(hash_new());
    if crate::string::DEF_INT.load(std::sync::atomic::Ordering::Relaxed) == u64::MAX {
        hash_copy_into(h, env);
    } else {
        for (k, v) in hash_pairs(env) {
            let key = root(env_string(th, k)?);
            let value = root(env_string(th, v)?);
            hash_set(th, h, key, value)?;
        }
    }
    Ok(h)
}
fn env_remove(th: &mut Thread, env: Value, k: Value) -> R<Option<Value>> {
    use std::os::unix::ffi::OsStrExt;
    let name = str_bytes(k).as_slice();
    if !name.is_empty() && !name.contains(&b'=') && !name.contains(&0) {
        unsafe { std::env::remove_var(std::ffi::OsStr::from_bytes(name)) };
        if name == b"TZ" { env_changed("TZ"); }
    }
    hash_delete(th, env, k)
}
fn env_store(th: &mut Thread, env: Value, k: Value, value: Value) -> R {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    if value.is_nil() {
        env_remove(th, env, k)?;
        return Ok(Value::NIL);
    }
    let _guard = root_scope();
    let value = root(expect_str(th, value)?);
    // value.to_str can mutate the key. Validate both just before set_var.
    let (key, bytes) = (str_bytes(k).as_slice(), str_bytes(value).as_slice());
    if key.contains(&0) {
        return Err(th.arg_error("bad environment variable name: contains null byte"));
    }
    if bytes.contains(&0) {
        return Err(th.arg_error("bad environment variable value: contains null byte"));
    }
    if key.is_empty() || key.contains(&b'=') {
        return Err(th.raise(crate::exception::errno_class(libc::EINVAL), format!("Invalid argument - setenv({})", str_lossy(k))));
    }
    let raw_key = OsStr::from_bytes(key);
    let raw_val = OsStr::from_bytes(bytes);
    if std::env::var_os(raw_key).as_deref() != Some(raw_val) {
        unsafe { std::env::set_var(raw_key, raw_val) };
        if key == b"TZ" { env_changed("TZ"); }
    }
    if hash_get(th, env, k)?.is_none_or(|old| str_bytes(old).as_slice() != bytes) {
        let stored_key = root(freeze(str_from_vec(key.to_vec(), ENC_UTF8)));
        let stored_value = root(freeze(str_from_vec(bytes.to_vec(), ENC_UTF8)));
        hash_set(th, env, stored_key, stored_value)?;
    }
    Ok(value)
}
/// CRuby commits each pair as it is visited. ENV.replace removes omitted
/// keys only after the replacement hash was traversed without an error.
fn env_update(th: &mut Thread, env: Value, args: &[Value], block: Value, replace: bool) -> R {
    if replace && args[0] == env { return Ok(env); }
    let _g = root_scope();
    let mut removed: std::collections::HashMap<Vec<u8>, Value> = if replace {
        hash_pairs(env).into_iter().map(|(k, _)| (str_bytes(k).to_vec(), root(k))).collect()
    } else {
        Default::default()
    };
    for &arg in args {
        if arg == env { continue; }
        let h = root(expect_hash(th, arg)?);
        hash_each(th, h, |th, k, mut v| {
            let _scope = root_scope();
            let key = root(env_key(th, k)?);
            if block.truthy() {
                if let Some(old) = hash_get(th, env, key)? {
                    let prev = root(env_string(th, old)?);
                    v = root(yield_(th, block, &[k, prev, v])?);
                }
            }
            env_store(th, env, key, v)?;
            if replace { removed.remove(str_bytes(key).as_slice()); }
            Ok(())
        })?;
    }
    for (_, k) in removed { env_remove(th, env, k)?; }
    Ok(env)
}
/// ENV["TZ"] changes must reach localtime_r (glibc reads TZ once unless tzset is called)
fn env_changed(k: &str) {
    if k == "TZ" {
        extern "C" {
            fn tzset();
        }
        unsafe { tzset() };
        crate::time::timezone_changed();
    }
}

/// Default `$LOAD_PATH` (see lib/README.md):
/// 1. `$JDRUBY_LIB` (':'-separated) when set;
/// 2. installed layout under `<prefix>/lib/jdruby` and native extensions
///    in the executable's sibling directory `jdruby-ext`;
/// 3. development layout: this repo's `lib/` (jdruby's own replacements, found via the
///    build-time manifest dir) and the synced reference stdlib `<repo>/../stdlib-4.0`
///    (written by `tools/stdlib_sync.sh`).
/// Our replacements always come before the reference copy.
pub fn default_load_path() -> Vec<String> {
    use std::path::PathBuf;
    // AOT executable: its embedded library directories only (cg18)
    if let Some(v) = jdruby_runtime::vfs::load_path() {
        return v.clone();
    }
    let mut out: Vec<String> = vec![];
    let mut add = |p: PathBuf, optional: bool| {
        if optional || p.is_dir() {
            let s = std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy().into_owned();
            if !out.contains(&s) {
                out.push(s);
            }
        }
    };
    if let Ok(v) = std::env::var("JDRUBY_LIB") {
        for d in v.split(':').filter(|d| !d.is_empty()) {
            add(PathBuf::from(d), false);
        }
    }
    if let Some(bin) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        let lib = bin.parent().unwrap_or(&bin).join("lib/jdruby");
        // A site library can be installed after startup. Keep its slot
        // in the search order even before the directory exists.
        add(lib.join("site"), true);
        add(lib.join("jdruby"), false);
        add(lib.join("jdruby-ext"), false);
        add(bin.join("jdruby-ext"), false);
        add(lib.join("4.0"), false);
    }
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    add(repo.join("lib"), false);
    add(repo.join("..").join("stdlib-4.0"), false);
    out
}

fn os_id2ref(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    crate::kernel::warn_deprecated(th, "ObjectSpace._id2ref is deprecated")?;
    let id = expect_integer(th, a[0])?;
    let Some(n) = int_to_i64(id) else {
        return Err(th.range_error(format!("{} is not an id value", int_to_s(id, 10))));
    };
    let obj = object_from_id(th, n)?;
    if ractor_seen() && !crate::conc::ractor_shareable(obj) {
        return Err(th.range_error(format!("{n} is the id of an unshareable object on multi-ractor")));
    }
    Ok(obj)
}

/// ObjectSpace.define_finalizer / undefine_finalizer (compat4: they were no-ops, so
/// Tempfiles were never removed by GC: rack-test uploaded_file_spec).
///
/// Objects with finalizers are kept by address in `ENTRIES` (not traced: weak); after
/// each collection a weak callback moves the entries of dead objects to `PENDING` and
/// rewrites the addresses of evacuated survivors. Pending procs run (with the object id)
/// after GC.start / GC.garbage_collect / ObjectSpace.garbage_collect and at the next
/// define_finalizer, outside the collector. The procs and ids are rooted.
pub mod fin {
    use crate::util::*;
    use jdruby_runtime::*;
    struct Entry {
        obj: Value,
        id: Value,
        procs: Vec<Value>,
    }
    static mut ENTRIES: Vec<Entry> = Vec::new();
    static mut PENDING: Vec<(Value, Vec<Value>)> = Vec::new();
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static ONCE: std::sync::Once = std::sync::Once::new();
    fn entries() -> &'static mut Vec<Entry> {
        unsafe { &mut *(&raw mut ENTRIES) }
    }
    fn pending() -> &'static mut Vec<(Value, Vec<Value>)> {
        unsafe { &mut *(&raw mut PENDING) }
    }
    unsafe fn roots(v: &mut jdruby_gc::Visitor) {
        for e in entries().iter_mut() {
            v.visit_slot(&mut e.id);
            for p in e.procs.iter_mut() {
                v.visit_slot(p);
            }
        }
        for (id, ps) in pending().iter_mut() {
            v.visit_slot(id);
            for p in ps.iter_mut() {
                v.visit_slot(p);
            }
        }
    }
    /// gcx5: young-entry state of the finalizer table.
    static FIN_WT: jdruby_gc::WeakTable = jdruby_gc::WeakTable::new();
    unsafe fn weak(cx: &jdruby_gc::WeakCtx) {
        if cx.skip(&FIN_WT) {
            return;
        }
        weak_walk(cx);
        cx.done(&FIN_WT);
    }
    unsafe fn weak_walk(cx: &jdruby_gc::WeakCtx) {
        let es = entries();
        let mut i = 0;
        while i < es.len() {
            if cx.is_alive(es[i].obj) {
                es[i].obj = cx.forwarded(es[i].obj);
                i += 1;
            } else {
                let e = es.swap_remove(i);
                cx.note_finalizer();
                pending().push((e.id, e.procs));
            }
        }
    }
    fn init() {
        ONCE.call_once(|| {
            jdruby_gc::add_root_provider(roots);
            jdruby_gc::add_weak_callback(weak);
            // CRuby runs every remaining finalizer at exit (after at_exit handlers),
            // before stdout is flushed by the next hook
            vm().shutdown_hooks.insert(0, run_all);
        });
    }
    fn run_all(th: &mut Thread) {
        // A callback can call exit, which invokes shutdown hooks recursively.
        // Leave this batch to the outer drain instead of spinning on PENDING.
        if RUNNING.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        // A finalizer can define more finalizers (or even call exit).
        // Finish a batch before starting the next, in registration order.
        while !entries().is_empty() || !pending().is_empty() {
            for e in std::mem::take(entries()) {
                pending().push((e.id, e.procs));
            }
            pending().reverse();
            let _ = run_pending(th);
        }
    }
    fn attach(obj: Value, procs: Vec<Value>) {
        let id = object_id(obj);
        unsafe { jdruby_gc::set_finalizable(obj.as_ptr()) };
        FIN_WT.touch_if_young(obj);
        entries().push(Entry { obj, id, procs });
    }
    pub fn copy(dst: Value, src: Value) {
        if hdr(src).flags & FL_FINALIZE != 0 {
            if let Some(ps) = entries().iter().find(|e| e.obj == src).map(|e| e.procs.clone()) {
                attach(dst, ps);
            }
        }
    }
    pub fn define(th: &mut Thread, _s: Value, a: &[Value], b: Value) -> R {
        if a.is_empty() || a.len() > 2 {
            return Err(th.arg_error(format!("wrong number of arguments (given {}, expected 1..2)", a.len())));
        }
        let obj = block_escape(a[0]);
        if !obj.is_heap() {
            return Err(th.arg_error(format!("cannot define finalizer for {}", class_name(obj_class(obj)))));
        }
        if is_frozen(obj) {
            return Err(raise_frozen(th, obj));
        }
        let p = block_escape(if a.len() > 1 { a[1] } else { b });
        if p.is_nil() && a.len() < 2 {
            return Err(th.arg_error("tried to create Proc object without a block"));
        }
        if !respond_to(p, intern("call"), true) {
            let cn = class_name(obj_class(p));
            return Err(th.arg_error(format!("wrong type argument {} (should be callable)", cn)));
        }
        if (is_proc(p) && rproc(p).self_ == obj)
            || typed::<crate::proc_::MethodObj>(p).is_some_and(|m| m.bound && m.recv == obj)
        {
            crate::kernel::warn_at_caller(th, "finalizer references object to be finalized", false)?;
        }
        init();
        run_pending(th)?;
        let result = |handler| freeze(ary_new(vec![Value::fixnum(0), handler]));
        if hdr(obj).flags & FL_FINALIZE != 0 {
            // Equality can run Ruby, mutate ENTRIES and trigger GC. Keep the
            // candidate handlers rooted without borrowing the table across it.
            let _g = root_scope();
            let handlers = entries().iter().find(|e| e.obj == obj).map(|e| e.procs.clone()).unwrap_or_default();
            root_all(&handlers);
            for old in handlers {
                if old == p || call(th, old, sym::EQ, &[p])?.truthy() {
                    return Ok(result(old));
                }
            }
            if let Some(e) = entries().iter_mut().find(|e| e.obj == obj) {
                e.procs.push(p);
                return Ok(result(p));
            }
        }
        attach(obj, vec![p]);
        Ok(result(p))
    }
    pub fn undefine(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
        let obj = block_escape(a[0]);
        if is_frozen(obj) {
            return Err(raise_frozen(th, obj));
        }
        if hdr(obj).flags & FL_FINALIZE != 0 {
            entries().retain(|e| e.obj != obj);
            jdruby_gc::fl_clear(obj, FL_FINALIZE);
        }
        Ok(obj)
    }
    /// Drain only from the outermost invocation. A callback can run GC.start
    /// or define a finalizer, and its exception must not replace the caller's.
    pub fn run_pending(th: &mut Thread) -> R<()> {
        crate::io::ownership::drain();
        use std::sync::atomic::Ordering;
        if pending().is_empty() || RUNNING.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                RUNNING.store(false, Ordering::Release);
            }
        }
        let _guard = Guard;
        let _outer = root_scope();
        let saved = root(th.clear_pending());
        let error = root(th.errinfo);
        while let Some((id, ps)) = pending().pop() {
            let _g = root_scope();
            root(id);
            root_all(&ps);
            for p in ps {
                th.errinfo = error;
                if call(th, p, intern("call"), &[id]).is_err() {
                    let e = root(th.clear_pending());
                    if is_exception(e) && !gvar_raw("$VERBOSE").is_nil() {
                        let msg = format_exception(th, e);
                        let _ = crate::kernel::warn_at_caller(th, &format!("Exception in finalizer\n{}", msg.trim_end()), false);
                    }
                    th.clear_pending();
                }
            }
        }
        th.head.pending = saved;
        th.errinfo = error;
        Ok(())
    }
}
