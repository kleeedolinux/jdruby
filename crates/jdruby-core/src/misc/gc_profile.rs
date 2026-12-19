//! Ruby views of the collector's completed cycles. Copy native data under
//! the heap lock before allocating any Ruby objects or invoking IO#write.
use crate::util::*;
use jdruby_gc::profile;
use jdruby_runtime::*;
use std::fmt::Write;

fn flags(f: profile::Flags) -> [(&'static str, Value); 6] {
    let major = if !f.major {
        Value::NIL
    } else if f.forced {
        intern("force")
    } else {
        intern("oldgen")
    };
    [
        ("major_by", major),
        ("gc_by", intern(if f.manual { "method" } else { "newobj" })),
        ("have_finalizer", bool_v(f.finalizers)),
        ("immediate_sweep", bool_v(f.immediate_sweep)),
        ("weak_references_count", fix(f.weak as i64)),
        ("retained_weak_references_count", fix(f.retained as i64)),
    ]
}

fn latest(th: &mut Thread, _: Value, a: &[Value], _: Value) -> R {
    check_args(th, a, 0, 1)?;
    let (f, need, state) = profile::latest();
    let extra = [
        ("need_major_by", if need { intern("oldgen") } else { Value::NIL }),
        ("state", intern(state)),
    ];
    let pairs = flags(f).into_iter().chain(extra);
    let h = match a.first().copied() {
        None | Some(Value::NIL) => hash_new(),
        Some(h) if is_hash(h) => h,
        Some(k) if k.is_static_sym() || is_kind(k, Kind::Symbol) => {
            let name = sym_str(k);
            for (key, value) in pairs {
                if key == name {
                    return Ok(value);
                }
            }
            return Err(th.arg_error(format!("unknown key: {name}")));
        }
        _ => return Err(th.type_error("non-hash or symbol given")),
    };
    let _scope = root_scope();
    root(h);
    for (k, v) in pairs {
        hash_set(th, h, intern(k), v)?;
    }
    Ok(h)
}

fn raw_data(th: &mut Thread, _: Value, _: &[Value], _: Value) -> R {
    let Some((_, records)) = profile::snapshot() else { return Ok(Value::NIL) };
    let _outer = root_scope();
    let out = root(ary_new(Vec::with_capacity(records.len())));
    for r in records {
        let _scope = root_scope();
        let h = root(hash_new());
        let causes = root(hash_new());
        for (k, v) in flags(r.flags) {
            hash_set(th, causes, intern(k), v)?;
        }
        hash_set(th, h, intern("GC_FLAGS"), causes)?;
        for (name, ns) in [("GC_TIME", r.gc_ns), ("GC_INVOKE_TIME", r.invoke_ns)] {
            let value = root(float_new(ns as f64 / 1e9));
            hash_set(th, h, intern(name), value)?;
        }
        for (name, n) in [
            ("HEAP_USE_SIZE", r.used as u64),
            ("HEAP_TOTAL_SIZE", r.total as u64),
            ("HEAP_TOTAL_OBJECTS", r.objects),
            ("MOVED_OBJECTS", r.moved),
        ] {
            hash_set(th, h, intern(name), fix(n as i64))?;
        }
        hash_set(th, h, intern("GC_IS_MARKED"), Value::TRUE)?;
        ary_push(out, h);
    }
    Ok(out)
}

fn result() -> String {
    let Some((count, records)) = profile::snapshot() else { return String::new() };
    if records.is_empty() {
        return String::new();
    }
    let mut s = format!("GC {count} invokes.\n");
    s.push_str("Index    Invoke Time(sec)       Use Size(byte)     Total Size(byte)         Total Object                    GC Time(ms)\n");
    for (i, r) in records.iter().enumerate() {
        let _ = writeln!(
            s,
            "{:5} {:19.3} {:20} {:20} {:20} {:30.20}",
            i + 1,
            r.invoke_ns as f64 / 1e9,
            r.used,
            r.total,
            r.objects,
            r.gc_ns as f64 / 1e6,
        );
    }
    s
}

pub(super) fn install(gc: Value) {
    def_s(gc, "latest_gc_info", -1, latest);
    def_s(gc, "measure_total_time", 0, |_, _, _, _| Ok(bool_v(profile::measuring())));
    def_s(gc, "measure_total_time=", 1, |_, _, a, _| {
        profile::set_measure(a[0].truthy());
        Ok(a[0])
    });
    def_s(gc, "total_time", 0, |_, _, _, _| Ok(fix(profile::measured_ns() as i64)));
    def_s(gc, "verify_internal_consistency", 0, |th, _, _, _| {
        jdruby_gc::verify_internal_consistency().map_err(|err| th.runtime_error(err))?;
        Ok(Value::NIL)
    });
    let prof = define_module_under(gc, "Profiler");
    def_s(prof, "enabled?", 0, |_, _, _, _| Ok(bool_v(profile::enabled())));
    def_s(prof, "enable", 0, |_, _, _, _| {
        profile::set_enabled(true);
        Ok(Value::NIL)
    });
    def_s(prof, "disable", 0, |_, _, _, _| {
        profile::set_enabled(false);
        Ok(Value::NIL)
    });
    def_s(prof, "clear", 0, |_, _, _, _| {
        profile::clear();
        Ok(Value::NIL)
    });
    def_s(prof, "result", 0, |_, _, _, _| Ok(str_from(result())));
    def_s(prof, "report", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        let data = result();
        if !data.is_empty() {
            let _scope = root_scope();
            let io = root(a.first().copied().unwrap_or_else(|| gvar_raw("$stdout")));
            let text = root(str_from(data));
            call(th, io, intern("write"), &[text])?;
        }
        Ok(Value::NIL)
    });
    def_s(prof, "raw_data", 0, raw_data);
    def_s(prof, "total_time", 0, |_, _, _, _| Ok(float_new(profile::elapsed_ns() as f64 / 1e9)));
}
