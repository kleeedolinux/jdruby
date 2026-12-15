//! Hashes.
use crate::jmp::{catch, ok, throw};
use crate::*;
use jdruby_runtime::*;
use std::ffi::{c_int, c_long, c_void};

pub const ST_CONTINUE: c_int = 0;
pub const ST_STOP: c_int = 1;
pub const ST_DELETE: c_int = 2;
pub const ST_CHECK: c_int = 3;

fn need_hash(v: Value) -> Value {
    if is_hash(v) {
        return v;
    }
    match ok(check_hash(th(), v)) {
        Some(h) => h,
        None => ok(Err::<Value, Exc>(raise_conv(th(), v, "Hash"))),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_new() -> Value {
    hash_new()
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_new_capa(_n: c_long) -> Value {
    hash_new()
}
#[no_mangle]
pub unsafe extern "C" fn rb_ident_hash_new() -> Value {
    let h = hash_new();
    ok(call(th(), h, intern("compare_by_identity"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_aref(h: Value, k: Value) -> Value {
    ok(hash_aref(th(), h, k))
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_aset(h: Value, k: Value, v: Value) -> Value {
    ok(check_frozen(th(), h));
    let k = if is_string(k) && !is_frozen(k) {
        let d = crate::string::rb_str_dup(k);
        freeze(d)
    } else {
        k
    };
    ok(hash_set(th(), h, k, v));
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_lookup2(h: Value, k: Value, def: Value) -> Value {
    ok(hash_get(th(), h, k)).unwrap_or(def)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_lookup(h: Value, k: Value) -> Value {
    rb_hash_lookup2(h, k, Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_fetch(h: Value, k: Value) -> Value {
    ok(call(th(), h, intern("fetch"), &[k]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_delete(h: Value, k: Value) -> Value {
    ok(check_frozen(th(), h));
    ok(hash_delete(th(), h, k)).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_delete_if(h: Value) -> Value {
    let blk = frame_block(th().head.frame);
    ok(call_blk(th(), h, intern("delete_if"), &[], blk))
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_clear(h: Value) -> Value {
    ok(check_frozen(th(), h));
    hash_clear(h);
    h
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_size(h: Value) -> Value {
    Value::fixnum(hash_len(h) as i64)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_size_num(h: Value) -> usize {
    hash_len(h)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rhash_size(h: Value) -> usize {
    hash_len(h)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_keys(h: Value) -> Value {
    ary_new(hash_pairs(h).into_iter().map(|p| p.0).collect())
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_values(h: Value) -> Value {
    ary_new(hash_pairs(h).into_iter().map(|p| p.1).collect())
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_has_key(h: Value, k: Value) -> Value {
    Value::from_bool(ok(hash_get(th(), h, k)).is_some())
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_dup(h: Value) -> Value {
    ok(call(th(), h, intern("dup"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_freeze(h: Value) -> Value {
    freeze(h)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_set_ifnone(h: Value, v: Value) -> Value {
    hash_set_default(h, v);
    h
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_update_by(h1: Value, h2: Value, _f: *const c_void) -> Value {
    ok(call(th(), h1, intern("update"), &[h2]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_bulk_insert(n: c_long, argv: *const Value, h: Value) {
    let v = vals(argv, n as c_int);
    let mut i = 0;
    while i + 1 < v.len() {
        rb_hash_aset(h, v[i], v[i + 1]);
        i += 2;
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_foreach(h: Value, func: *const c_void, arg: Value) {
    let t = th();
    let pairs = hash_pairs(h);
    let _g = root_scope();
    root_pairs(&pairs);
    let mut del = vec![];
    for (k, v) in pairs {
        let r = catch(|| {
            let g: unsafe extern "C" fn(Value, Value, Value) -> c_int = std::mem::transmute(func);
            Value::fixnum(g(k, v, arg) as i64)
        });
        match r {
            Err(_) => {
                drop(del);
                throw()
            }
            Ok(x) => match x.as_fixnum() as c_int {
                ST_STOP => break,
                ST_DELETE => del.push(k),
                _ => {}
            },
        }
    }
    for k in del {
        let _ = ok(hash_delete(t, h, k));
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_hash_type(v: Value) -> Value {
    ok(check_hash(th(), v)).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_Hash(v: Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("Hash"), &[v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_to_hash_type(v: Value) -> Value {
    need_hash(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_tbl(_h: Value, _f: *const i8, _l: c_int) -> *mut c_void {
    std::ptr::null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash(v: Value) -> Value {
    ok(call(th(), v, intern("hash"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_start(h: u64) -> u64 {
    h ^ 0x9e3779b97f4a7c15
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_uint(h: u64, i: u64) -> u64 {
    (h ^ i).wrapping_mul(0xff51afd7ed558ccd).rotate_left(31)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_uint32(h: u64, i: u32) -> u64 {
    rb_hash_uint(h, i as u64)
}
#[no_mangle]
pub unsafe extern "C" fn rb_hash_end(h: u64) -> u64 {
    let mut x = h;
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^= x >> 33;
    x
}
#[no_mangle]
pub unsafe extern "C" fn rb_env_clear() -> Value {
    Value::NIL
}
