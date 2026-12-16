//! Arrays. `RARRAY_PTR` hands out the element buffer and records the array
//! in the remembered set (C may store through it without barriers).
use crate::jmp::{ok, raise};
use crate::*;
use jdruby_runtime::*;
use std::ffi::{c_int, c_long};

fn need_ary(v: Value) -> Value {
    if is_array(v) { v } else { ok(expect_ary(th(), v)) }
}
fn modify(a: Value) {
    ok(check_frozen(th(), a));
}

#[no_mangle]
pub unsafe extern "C" fn rb_jd_rarray_len(a: Value) -> c_long {
    ary_ref(a).len() as c_long
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rarray_ptr(a: Value) -> *mut Value {
    remember_obj(a);
    // yj9: a copy-on-write Array gets its own elements first
    ary(a).unshare();
    // C keeps the element pointer: neither the Array nor its buffer moves
    jdruby_gc::pin_permanent(a);
    if let Some(b) = ary(a).buffer() {
        jdruby_gc::pin_permanent(b);
    }
    ary(a).as_mut_ptr_raw()
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rarray_aref(a: Value, i: c_long) -> Value {
    ary_ref(a).get(i as usize).copied().unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_rarray_aset(a: Value, i: c_long, v: Value) {
    ary_set(a, i as usize, v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_new() -> Value {
    ary_new(vec![])
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_new_capa(n: c_long) -> Value {
    ary_with_capacity(n.max(0) as usize, vm().c.array)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_new_from_values(n: c_long, p: *const Value) -> Value {
    ary_from_slice(vals(p, n as c_int))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_new4(n: c_long, p: *const Value) -> Value {
    rb_ary_new_from_values(n, p)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_tmp_new(n: c_long) -> Value {
    rb_ary_new_capa(n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_hidden_new(n: c_long) -> Value {
    rb_ary_new_capa(n)
}
#[no_mangle]
pub unsafe extern "C" fn rb_assoc_new(a: Value, b: Value) -> Value {
    ary_from_slice(&[a, b])
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_push(a: Value, v: Value) -> Value {
    modify(a);
    ary_push(a, v);
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_cat(a: Value, p: *const Value, n: c_long) -> Value {
    modify(a);
    for &v in vals(p, n as c_int) {
        ary_push(a, v);
    }
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_pop(a: Value) -> Value {
    modify(a);
    ary(a).pop().unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_shift(a: Value) -> Value {
    modify(a);
    if ary_ref(a).is_empty() { Value::NIL } else { ary(a).remove(0) }
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_unshift(a: Value, v: Value) -> Value {
    modify(a);
    ary(a).insert(0, v);
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_store(a: Value, i: c_long, v: Value) {
    modify(a);
    let len = ary_ref(a).len() as c_long;
    let i = if i < 0 { i + len } else { i };
    if i < 0 {
        raise(vm().c.index_error, &format!("index {} too small for array; minimum: -{}", i - len, len));
    }
    let i = i as usize;
    if i >= ary_ref(a).len() {
        ary(a).resize(i + 1, Value::NIL);
    }
    ary_set(a, i, v);
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_entry(a: Value, i: c_long) -> Value {
    let len = ary_ref(a).len() as c_long;
    let i = if i < 0 { i + len } else { i };
    if i < 0 || i >= len { Value::NIL } else { ary_ref(a)[i as usize] }
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_aref(argc: c_int, argv: *const Value, a: Value) -> Value {
    ok(call(th(), a, intern("[]"), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_dup(a: Value) -> Value {
    ary_from_slice(ary_ref(a))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_resurrect(a: Value) -> Value {
    rb_ary_dup(a)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_clear(a: Value) -> Value {
    modify(a);
    ary(a).clear();
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_concat(a: Value, b: Value) -> Value {
    modify(a);
    let b = need_ary(b);
    let v = ary_ref(b).clone();
    ary(a).extend_from_slice(&v);
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_plus(a: Value, b: Value) -> Value {
    let b = need_ary(b);
    let mut v = ary_ref(a).clone();
    v.extend_from_slice(ary_ref(b));
    ary_new(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_join(a: Value, sep: Value) -> Value {
    ok(call(th(), a, intern("join"), &[sep]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_reverse(a: Value) -> Value {
    modify(a);
    ary(a).reverse();
    remember_obj(a);
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_rotate(a: Value, n: c_long) -> Value {
    ok(call(th(), a, intern("rotate!"), &[Value::fixnum(n as i64)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_includes(a: Value, v: Value) -> Value {
    let items = ary_ref(a).clone();
    for x in items {
        if ok(rb_eq(th(), x, v)) {
            return Value::TRUE;
        }
    }
    Value::FALSE
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_delete(a: Value, v: Value) -> Value {
    ok(call(th(), a, intern("delete"), &[v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_delete_at(a: Value, i: c_long) -> Value {
    ok(call(th(), a, intern("delete_at"), &[Value::fixnum(i as i64)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_to_ary(v: Value) -> Value {
    if is_array(v) {
        return v;
    }
    match ok(check_ary(th(), v)) {
        Some(a) => a,
        None => ary_from_slice(&[v]),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_to_s(a: Value) -> Value {
    ok(inspect_str(th(), a).map(str_from))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_subseq(a: Value, beg: c_long, len: c_long) -> Value {
    let n = ary_ref(a).len() as c_long;
    if beg > n || beg < 0 || len < 0 {
        return Value::NIL;
    }
    let end = (beg + len).min(n);
    ary_from_slice(&ary_ref(a)[beg as usize..end as usize])
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_freeze(a: Value) -> Value {
    freeze(a)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_sort(a: Value) -> Value {
    ok(call(th(), a, intern("sort"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_sort_bang(a: Value) -> Value {
    ok(call(th(), a, intern("sort!"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_resize(a: Value, n: c_long) -> Value {
    modify(a);
    ary(a).resize(n.max(0) as usize, Value::NIL);
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_replace(a: Value, b: Value) -> Value {
    modify(a);
    let v = ary_ref(need_ary(b)).clone();
    ary_replace(a, v);
    a
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_last(argc: c_int, argv: *const Value, a: Value) -> Value {
    ok(call(th(), a, intern("last"), vals(argv, argc)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_assoc(a: Value, k: Value) -> Value {
    ok(call(th(), a, intern("assoc"), &[k]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_rassoc(a: Value, k: Value) -> Value {
    ok(call(th(), a, intern("rassoc"), &[k]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_cmp(a: Value, b: Value) -> Value {
    ok(call(th(), a, intern("<=>"), &[b]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_each(a: Value) -> Value {
    let blk = frame_block(th().head.frame);
    ok(call_blk(th(), a, intern("each"), &[], blk))
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_shared_with_p(_a: Value, _b: Value) -> Value {
    Value::FALSE
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_detransient(_a: Value) {}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_ptr_use_start(a: Value) -> *mut Value {
    rb_jd_rarray_ptr(a)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ary_ptr_use_end(a: Value) {
    remember_obj(a);
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_array_type(v: Value) -> Value {
    ok(check_ary(th(), v)).unwrap_or(Value::NIL)
}
#[no_mangle]
pub unsafe extern "C" fn rb_Array(v: Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("Array"), &[v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_get_values_at(_obj: Value, _olen: c_long, _argc: c_int, _argv: *const Value, _f: *const std::ffi::c_void) -> Value {
    raise(vm().c.not_implemented_error, "rb_get_values_at")
}
