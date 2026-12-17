//! yj2: per-site inline caches for scoped (`Foo::Bar`) and top-level (`::Foo`)
//! constant reads (CRuby `opt_getconstant_path`). A hit compares the global
//! constant serial (vm.const_serial, bumped on constant set/remove,
//! include/prepend/extend, private_constant, deprecate_constant) and, for the
//! scoped form, the base module. Only a plain hit is cached: found in a
//! constant table on the lookup path with no pending autoload ahead of it, not
//! private, not deprecated, not produced by const_missing. Cached values are
//! reachable from the constant table they were read from; a removal bumps the
//! serial before the cached word could be stale.
//! Kill switch: JDRUBY_CONST_IC=0 (ops lower to the generic path).
use jdruby_runtime as rt;
use rt::{Value, ThreadHead};
use std::sync::OnceLock;

pub(crate) fn enabled() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| std::env::var("JDRUBY_CONST_IC").map_or(true, |v| v != "0"))
}

/// [serial, base bits, value bits]; serial 0 = empty.
pub(crate) type ScopedIc = [u64; 3];

#[inline(always)]
pub(crate) fn serial() -> u64 {
    unsafe { std::ptr::read_volatile(&rt::vm().const_serial as *const u64) }
}

/// The value a plain (side-effect-free) lookup of `k::name` finds, None when
/// the lookup would need an autoload or const_missing.
fn plain(k: Value, name: Value, exclude_object: bool) -> Option<Value> {
    let obj = rt::vm().c.object;
    let mut chain = rt::const_chain(k);
    if !exclude_object && (rt::cdata(k).is_module || rt::cdata(k).singleton) {
        chain.extend(rt::ancestors(obj).iter().copied());
    }
    for &a in chain.iter() {
        if exclude_object && a == obj && k != obj {
            if rt::const_get_own(obj, name).is_some() || rt::cdata(obj).autoload.contains_key(&name.0) {
                return None;
            }
            continue;
        }
        if let Some(v) = rt::const_get_own(a, name) {
            return Some(v);
        }
        if rt::cdata(a).autoload.contains_key(&name.0) {
            return None;
        }
    }
    None
}

fn deprecated(k: Value, name: Value) -> bool {
    rt::DEPRECATED_CONSTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(&(k.0, name.0)))
}

pub(crate) unsafe fn scoped_miss(th: *mut ThreadHead, base: Value, name: Value, c: *mut ScopedIc) -> Value {
    let s0 = serial();
    let v = rt::jd_rt_const_get_from(th, base, name);
    // compat11: no caching once a Ractor exists (runtime checks every read)
    if !v.is_undef() && !rt::vm::ractor_seen() && serial() == s0 && plain(base, name, true).is_some_and(|p| p.0 == v.0) && !deprecated(base, name) {
        *c = [s0, base.0, v.0];
    }
    v
}

pub(crate) unsafe extern "C" fn scoped_get(th: *mut ThreadHead, base: Value, name: Value, c: *mut ScopedIc) -> Value {
    let w = &*c;
    if w[0] == serial() && w[1] == base.0 {
        return Value(w[2]);
    }
    scoped_miss(th, base, name, c)
}

/// words: [serial, value bits].
pub(crate) unsafe fn top_miss(th: *mut ThreadHead, name: Value, c: *mut rt::SlotCache) -> Value {
    let s0 = serial();
    let v = rt::jd_rt_const_get_top(th, name);
    let obj = rt::vm().c.object;
    if !v.is_undef() && v.0 != 0 && !rt::vm::ractor_seen() && serial() == s0 && plain(obj, name, false).is_some_and(|p| p.0 == v.0) && !deprecated(obj, name) {
        (*c).words = [s0, v.0];
    }
    v
}
