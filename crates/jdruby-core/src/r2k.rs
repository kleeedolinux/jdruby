//! `ruby2_keywords`: Module#ruby2_keywords, Proc#ruby2_keywords, top-level
//! `ruby2_keywords`, Hash.ruby2_keywords_hash? / Hash.ruby2_keywords_hash.
//! The flag itself (FL_RUBY2_KW on method entries, Procs and Hashes) and its
//! effect on calls live in jdruby-runtime call.rs (`r2k_mark`, `r2k_splat`).
use jdruby_runtime::*;

/// rb_warn: "<file>:<line>: warning: <msg>" via Warning.warn unless $VERBOSE is nil.
fn warn(th: &mut Thread, msg: &str) -> R<()> {
    if gvar_raw("$VERBOSE").is_nil() {
        return Ok(());
    }
    let bt = backtrace(th, 0);
    let pre = match bt.first() {
        Some(l) => format!("{}: warning: ", l.split(":in ").next().unwrap_or(l)),
        None => "warning: ".to_string(),
    };
    let m = str_from(format!("{}{}\n", pre, msg));
    let w = vm().c.warning;
    call(th, w, intern("warn"), &[m])?;
    Ok(())
}

/// Parameters accept `*rest` and no keywords.
fn r2k_ok(meta: *const FuncMeta) -> bool {
    if meta.is_null() {
        return false;
    }
    let ps = unsafe { &(*meta).params };
    ps.rest_slot >= 0 && ps.post == 0 && ps.kw_count == 0 && ps.kwrest_slot < 0 && ps.flags & (PARAM_FORWARD_ALL | PARAM_NO_KWARGS) == 0
}

fn mod_r2k(th: &mut Thread, s: Value, a: &[Value]) -> R {
    check_frozen(th, s)?;
    for &n in a {
        let n = expect_sym(th, n)?;
        let me = match find_method(s, n) {
            Some(me) if rme(me).kind != MeKind::Undef => me,
            _ => {
                return Err(raise_name_error(th, format!("undefined method '{}' for {} '{}'", sym_str(n), if is_module(s) && !is_class(s) { "module" } else { "class" }, class_name(s)), n, s));
            }
        };
        let m = rme(me);
        let meta = match m.kind {
            MeKind::Compiled => m.meta(),
            MeKind::Bmethod if is_proc(m.extra) && rproc(m.extra).native.is_none() => rproc(m.extra).meta,
            _ => {
                warn(th, &format!("Skipping set of ruby2_keywords flag for {} (method not defined in Ruby)", sym_str(n)))?;
                continue;
            }
        };
        if real_class(m.owner) != real_class(s) && m.owner != s {
            // CRuby only flags methods defined in the receiver itself
            warn(th, &format!("Skipping set of ruby2_keywords flag for {} (can only set in method defining module)", sym_str(n)))?;
            continue;
        }
        if r2k_ok(meta) {
            r2k_enable(me);
        } else {
            warn(th, &format!("Skipping set of ruby2_keywords flag for {} (method accepts keywords or post arguments or method does not accept argument splat)", sym_str(n)))?;
        }
    }
    Ok(Value::NIL)
}

fn proc_r2k(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    check_frozen(th, s)?;
    let p = rproc(s);
    if p.native.is_none() && r2k_ok(p.meta) {
        r2k_enable(s);
    } else {
        warn(th, "Skipping set of ruby2_keywords flag for proc (proc accepts keywords or post arguments or proc does not accept argument splat)")?;
    }
    Ok(s)
}

fn expect_hash(th: &mut Thread, v: Value) -> R {
    if !is_hash(v) {
        return Err(th.type_error(format!("wrong argument type {} (expected Hash)", class_name(obj_class(v)))));
    }
    Ok(v)
}

pub fn init() {
    let c = &vm().c;
    def_private(c.module, "ruby2_keywords", -1, |th, s, a, _| mod_r2k(th, s, a));
    def(c.proc_, "ruby2_keywords", 0, proc_r2k);
    def_s(c.hash, "ruby2_keywords_hash?", 1, |th, _, a, _| Ok(Value::from_bool(is_r2k_hash(expect_hash(th, a[0])?))));
    def_s(c.hash, "ruby2_keywords_hash", 1, |th, _, a, _| {
        let h = expect_hash(th, a[0])?;
        // rb_hash_dup: same class, ivars, default, compare_by_identity
        let d = call(th, h, intern("dup"), &[])?;
        r2k_set(d, true);
        Ok(d)
    });
    let sc = singleton_class_of(vm().main_obj).unwrap();
    def_private(sc, "ruby2_keywords", -1, |th, _, a, _| {
        let o = vm().c.object;
        mod_r2k(th, o, a)
    });
}
