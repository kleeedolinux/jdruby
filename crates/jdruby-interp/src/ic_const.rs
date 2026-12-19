//! yj2: per-site inline caches for scoped (`Foo::Bar`) and top-level (`::Foo`)
//! constant reads (CRuby `opt_getconstant_path`). A hit compares the global
//! constant serial (vm.const_serial, bumped on constant set/remove,
//! include/prepend/extend, private_constant, deprecate_constant) and, for the
//! scoped form, the base module. Only a plain hit is cached: found in a
//! constant table on the lookup path with no pending autoload ahead of it, not
//! private and not produced by const_missing. A deprecated reference warns
//! on the first read at each site, as in CRuby. Cached values are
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

/// Recheck the owner after the callback. A private constant can have a
/// user-defined const_missing returning exactly the hidden value.
fn plain(k: Value, name: Value, exclude_object: bool) -> Option<Value> {
    if rt::autoloads_active() {
        return None;
    }
    let (owner, v) = rt::plain_constant(k, name, exclude_object)?;
    (!rt::cdata(owner).private_consts.contains(&name.0)).then_some(v)
}

pub(crate) unsafe fn scoped_miss(th: *mut ThreadHead, base: Value, name: Value, c: *mut ScopedIc) -> Value {
    let s0 = serial();
    let v = rt::jd_rt_const_get_from(th, base, name);
    // compat11: no caching once a Ractor exists (runtime checks every read)
    if !v.is_undef() && !rt::vm::ractor_seen() && serial() == s0 && plain(base, name, true) == Some(v) {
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
    if !v.is_undef() && v.0 != 0 && !rt::vm::ractor_seen() && serial() == s0 && plain(obj, name, false) == Some(v) {
        (*c).words = [s0, v.0];
    }
    v
}
