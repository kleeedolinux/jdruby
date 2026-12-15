//! Numeric conversions, bignums, floats, rationals and complex numbers.
use crate::jmp::{ok, raise};
use crate::*;
use jdruby_runtime::*;
use std::ffi::{c_char, c_double, c_int, c_long, c_longlong, c_ulong, c_ulonglong, c_void};

fn range(msg: String) -> ! {
    raise(vm().c.range_error, &msg)
}
fn int_of(v: Value) -> Value {
    ok(expect_integer(th(), v))
}
fn big_desc(v: Value) -> &'static str {
    if is_bignum(v) { "bignum" } else { "integer" }
}

#[no_mangle]
pub unsafe extern "C" fn rb_num2long(v: Value) -> c_long {
    ok(expect_int(th(), v)) as c_long
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2ulong(v: Value) -> c_ulong {
    if is_float(v) {
        let f = float_val(v);
        if f > -9.3e18 && f < 1.85e19 {
            return if f < 0.0 { (f as i64) as u64 } else { f as u64 };
        }
        range(format!("float {} out of range of integer", float_to_s(f)));
    }
    let i = int_of(v);
    let b = big_of(i);
    if let Ok(x) = u64::try_from(&b) {
        return x;
    }
    if let Ok(x) = i64::try_from(&b) {
        return x as u64;
    }
    range(format!("{} too big to convert into 'unsigned long'", big_desc(i)))
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2ll(v: Value) -> c_longlong {
    rb_num2long(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2ull(v: Value) -> c_ulonglong {
    if is_bignum(v) && u64::try_from(&big_of(v)).is_err() && i64::try_from(&big_of(v)).is_err() {
        range("bignum too big to convert into 'unsigned long long'".into());
    }
    rb_num2ulong(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2int(v: Value) -> c_long {
    let i = rb_num2long(v);
    if i < i32::MIN as c_long || i > i32::MAX as c_long {
        range(format!("integer {i} too {} to convert to 'int'", if i < 0 { "small" } else { "big" }));
    }
    i
}
#[no_mangle]
pub unsafe extern "C" fn rb_fix2int(v: Value) -> c_long {
    rb_num2int(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2uint(v: Value) -> c_ulong {
    let i = rb_num2ulong(v);
    let s = i as i64;
    if s > u32::MAX as i64 || s < i32::MIN as i64 {
        range(format!("integer {s} too {} to convert to 'unsigned int'", if s < 0 { "small" } else { "big" }));
    }
    i
}
#[no_mangle]
pub unsafe extern "C" fn rb_fix2uint(v: Value) -> c_ulong {
    rb_num2uint(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2short(v: Value) -> i16 {
    let i = rb_num2long(v);
    if i < i16::MIN as c_long || i > i16::MAX as c_long {
        range(format!("integer {i} too {} to convert to 'short'", if i < 0 { "small" } else { "big" }));
    }
    i as i16
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2ushort(v: Value) -> u16 {
    let i = rb_num2long(v);
    if i < i16::MIN as c_long || i > u16::MAX as c_long {
        range(format!("integer {i} too {} to convert to 'unsigned short'", if i < 0 { "small" } else { "big" }));
    }
    i as u16
}
#[no_mangle]
pub unsafe extern "C" fn rb_fix2short(v: Value) -> i16 {
    rb_num2short(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2dbl(v: Value) -> c_double {
    if is_string(v) {
        raise(vm().c.type_error, "no implicit conversion to float from string");
    }
    if v.is_nil() {
        raise(vm().c.type_error, "no implicit conversion to float from nil");
    }
    if v == Value::TRUE || v == Value::FALSE {
        raise(vm().c.type_error, &format!("no implicit conversion to float from {}", v.truthy()));
    }
    ok(expect_f64(th(), v))
}
#[no_mangle]
pub unsafe extern "C" fn rb_num2chr_inline(v: Value) -> c_char {
    if is_string(v) {
        return str_bytes(v).first().copied().unwrap_or(0) as c_char;
    }
    rb_num2int(v) as c_char
}
#[no_mangle]
pub unsafe extern "C" fn rb_int2big(i: isize) -> Value {
    int_from_i64(i as i64)
}
#[no_mangle]
pub unsafe extern "C" fn rb_uint2big(i: usize) -> Value {
    int_from_i128(i as i128)
}
#[no_mangle]
pub unsafe extern "C" fn rb_int2inum(i: isize) -> Value {
    int_from_i64(i as i64)
}
#[no_mangle]
pub unsafe extern "C" fn rb_uint2inum(i: usize) -> Value {
    int_from_i128(i as i128)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ll2inum(i: c_longlong) -> Value {
    int_from_i64(i)
}
#[no_mangle]
pub unsafe extern "C" fn rb_ull2inum(i: c_ulonglong) -> Value {
    int_from_i128(i as i128)
}
#[no_mangle]
pub unsafe extern "C" fn rb_float_new(d: c_double) -> Value {
    float_new(d)
}
#[no_mangle]
pub unsafe extern "C" fn rb_float_new_in_heap(d: c_double) -> Value {
    float_new(d)
}
#[no_mangle]
pub unsafe extern "C" fn rb_float_value(v: Value) -> c_double {
    float_val(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_flo_is_infinite_p(v: Value) -> Value {
    let f = float_val(v);
    if f.is_infinite() { Value::fixnum(if f > 0.0 { 1 } else { -1 }) } else { Value::NIL }
}
#[no_mangle]
pub unsafe extern "C" fn rb_Integer(v: Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("Integer"), &[v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_Float(v: Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("Float"), &[v]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_to_int(v: Value) -> Value {
    int_of(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_to_int(v: Value) -> Value {
    if is_integer(v) {
        return v;
    }
    match ok(call_opt(th(), v, sym::TO_INT, &[])) {
        Some(i) if is_integer(i) => i,
        _ => Value::NIL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_to_integer(v: Value, _m: *const c_char) -> Value {
    rb_check_to_int(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_to_float(v: Value) -> Value {
    float_new(rb_num2dbl(v))
}
#[no_mangle]
pub unsafe extern "C" fn rb_check_to_float(v: Value) -> Value {
    match num_to_f64(v) {
        Some(f) => float_new(f),
        None => Value::NIL,
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_cstr2inum(s: *const c_char, base: c_int) -> Value {
    rb_str2inum(str_new(cbytes(s)), base)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str2inum(s: Value, base: c_int) -> Value {
    ok(call(th(), vm().c.kernel, intern("Integer"), &[s, Value::fixnum(base as i64)]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_cstr_to_inum(s: *const c_char, base: c_int, badcheck: c_int) -> Value {
    if badcheck != 0 {
        return rb_cstr2inum(s, base);
    }
    ok(call(th(), str_new(cbytes(s)), intern("to_i"), &[Value::fixnum(if base == 0 { 10 } else { base as i64 })]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_to_inum(s: Value, base: c_int, badcheck: c_int) -> Value {
    if badcheck != 0 {
        return rb_str2inum(s, base);
    }
    ok(call(th(), s, intern("to_i"), &[Value::fixnum(if base == 0 { 10 } else { base as i64 })]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_cstr_to_dbl(s: *const c_char, badcheck: c_int) -> c_double {
    rb_str_to_dbl(str_new(cbytes(s)), badcheck)
}
#[no_mangle]
pub unsafe extern "C" fn rb_str_to_dbl(s: Value, badcheck: c_int) -> c_double {
    let v = if badcheck != 0 { ok(call(th(), vm().c.kernel, intern("Float"), &[s])) } else { ok(call(th(), s, intern("to_f"), &[])) };
    float_val(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_dbl2big(d: c_double) -> Value {
    match f64_to_int(d) {
        Some(v) => v,
        None => raise(vm().c.float_domain_error, &float_to_s(d)),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_big2dbl(v: Value) -> c_double {
    int_to_f64(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_big2long(v: Value) -> c_long {
    match int_to_i64(v) {
        Some(i) => i,
        None => range("bignum too big to convert into 'long'".into()),
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_big2ulong(v: Value) -> c_ulong {
    rb_num2ulong(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_big2ll(v: Value) -> c_longlong {
    rb_big2long(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_big2ull(v: Value) -> c_ulonglong {
    rb_num2ulong(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_big2str(v: Value, base: c_int) -> Value {
    str_from(int_to_s(v, base as u32))
}
#[no_mangle]
pub unsafe extern "C" fn rb_fix2str(v: Value, base: c_int) -> Value {
    str_from(int_to_s(v, base as u32))
}
#[no_mangle]
pub unsafe extern "C" fn rb_int2str(v: Value, base: c_int) -> Value {
    str_from(int_to_s(v, base as u32))
}
#[no_mangle]
pub unsafe extern "C" fn rb_big_cmp(a: Value, b: Value) -> Value {
    ok(call(th(), a, intern("<=>"), &[b]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_big_eq(a: Value, b: Value) -> Value {
    Value::from_bool(ok(rb_eq(th(), a, b)))
}
macro_rules! binop {
    ($($f:ident = $op:literal),*) => {$(
        #[no_mangle]
        pub unsafe extern "C" fn $f(a: Value, b: Value) -> Value {
            ok(call(th(), a, intern($op), &[b]))
        }
    )*};
}
binop!(rb_big_plus = "+", rb_big_minus = "-", rb_big_mul = "*", rb_big_div = "/", rb_big_modulo = "%",
       rb_big_pow = "**", rb_big_and = "&", rb_big_or = "|", rb_big_xor = "^", rb_big_lshift = "<<",
       rb_big_rshift = ">>", rb_int_plus = "+", rb_int_minus = "-", rb_int_mul = "*", rb_int_div = "/",
       rb_int_modulo = "%", rb_int_pow = "**", rb_int_idiv = "div", rb_int_lshift = "<<", rb_int_and = "&",
       rb_int_cmp = "<=>", rb_int_equal = "==", rb_float_plus = "+", rb_float_minus = "-", rb_float_mul = "*",
       rb_float_div = "/", rb_float_pow = "**", rb_num_coerce_relop_ = "<=>");
#[no_mangle]
pub unsafe extern "C" fn rb_big_norm(v: Value) -> Value {
    v
}
#[no_mangle]
pub unsafe extern "C" fn rb_big_new(_len: usize, _sign: c_int) -> Value {
    Value::fixnum(0)
}
#[no_mangle]
pub unsafe extern "C" fn rb_big_sign(v: Value) -> c_int {
    (!int_is_neg(v)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn rb_jd_big_sign(v: Value) -> c_int {
    rb_big_sign(v)
}
#[no_mangle]
pub unsafe extern "C" fn rb_big_2comp(_v: Value) {}
#[no_mangle]
pub unsafe extern "C" fn rb_int_positive_pow(x: c_long, y: c_ulong) -> Value {
    int_from_big(BigInt::from(x).pow(y as u32))
}
#[no_mangle]
pub unsafe extern "C" fn rb_absint_size(v: Value, nlz: *mut c_int) -> usize {
    let b = big_of(int_of(v));
    let bytes = if b.magnitude().bits() == 0 { vec![] } else { b.magnitude().to_bytes_be() };
    if !nlz.is_null() {
        *nlz = bytes.first().map(|x| x.leading_zeros() as c_int).unwrap_or(0);
    }
    bytes.len()
}
#[no_mangle]
pub unsafe extern "C" fn rb_absint_singlebit_p(v: Value) -> c_int {
    let b = big_of(int_of(v));
    (b.magnitude().count_ones() == 1) as c_int
}

// rb_integer_pack / unpack flags
const INTEGER_PACK_MSWORD_FIRST: c_int = 0x01;
const INTEGER_PACK_LSWORD_FIRST: c_int = 0x02;
const INTEGER_PACK_MSBYTE_FIRST: c_int = 0x10;
const INTEGER_PACK_LSBYTE_FIRST: c_int = 0x20;
const INTEGER_PACK_NATIVE: c_int = 0x40;
const INTEGER_PACK_2COMP: c_int = 0x80;
const INTEGER_PACK_NEGATIVE: c_int = 0x200;
fn word_order(flags: c_int) -> (bool, bool) {
    let msw = flags & INTEGER_PACK_MSWORD_FIRST != 0;
    let msb = if flags & INTEGER_PACK_NATIVE != 0 { cfg!(target_endian = "big") } else { flags & INTEGER_PACK_MSBYTE_FIRST != 0 };
    let _ = (INTEGER_PACK_LSWORD_FIRST, INTEGER_PACK_LSBYTE_FIRST);
    (msw, msb)
}
/// Returns sign (-1, 0, +1; ±2 on overflow) like CRuby.
#[no_mangle]
pub unsafe extern "C" fn rb_integer_pack(v: Value, words: *mut c_void, numwords: usize, wordsize: usize, nails: usize, flags: c_int) -> c_int {
    let _ = nails;
    let b = big_of(int_of(v));
    let total = numwords * wordsize;
    let neg = b < BigInt::from(0);
    // little-endian byte image of |b| or two's complement
    let mut le: Vec<u8> = if flags & INTEGER_PACK_2COMP != 0 { b.to_signed_bytes_le() } else { b.magnitude().to_bytes_le() };
    let fill = if flags & INTEGER_PACK_2COMP != 0 && neg { 0xff } else { 0 };
    let overflow = {
        let mut sig = le.clone();
        while sig.len() > 1 && *sig.last().unwrap() == fill {
            sig.pop();
        }
        if flags & INTEGER_PACK_2COMP != 0 {
            sig.len() > total || (sig.len() == total && ((sig[total - 1] & 0x80 != 0) != neg))
        } else {
            sig.iter().rposition(|&x| x != 0).map(|p| p + 1).unwrap_or(0) > total
        }
    };
    le.resize(total.max(le.len()), fill);
    le.truncate(total);
    let (msw, msb) = word_order(flags);
    let out = std::slice::from_raw_parts_mut(words as *mut u8, total);
    for w in 0..numwords {
        let src = &le[w * wordsize..(w + 1) * wordsize];
        let dw = if msw { numwords - 1 - w } else { w };
        for i in 0..wordsize {
            let di = if msb { wordsize - 1 - i } else { i };
            out[dw * wordsize + di] = src[i];
        }
    }
    let s = if b == BigInt::from(0) { 0 } else if neg { -1 } else { 1 };
    if overflow { s * 2 } else { s }
}
#[no_mangle]
pub unsafe extern "C" fn rb_integer_unpack(words: *const c_void, numwords: usize, wordsize: usize, nails: usize, flags: c_int) -> Value {
    let _ = nails;
    let total = numwords * wordsize;
    let inp = std::slice::from_raw_parts(words as *const u8, total);
    let (msw, msb) = word_order(flags);
    let mut le = vec![0u8; total];
    for w in 0..numwords {
        let sw = if msw { numwords - 1 - w } else { w };
        for i in 0..wordsize {
            let si = if msb { wordsize - 1 - i } else { i };
            le[w * wordsize + i] = inp[sw * wordsize + si];
        }
    }
    let mut b = if flags & INTEGER_PACK_2COMP != 0 { BigInt::from_signed_bytes_le(&le) } else { { let mut x = le.clone(); x.push(0); BigInt::from_signed_bytes_le(&x) } };
    if flags & INTEGER_PACK_NEGATIVE != 0 && flags & INTEGER_PACK_2COMP == 0 {
        b = -b;
    }
    int_from_big(b)
}
#[no_mangle]
pub unsafe extern "C" fn rb_big_pack(v: Value, buf: *mut c_ulong, n: c_long) {
    rb_integer_pack(v, buf as *mut c_void, n as usize, 8, 0, INTEGER_PACK_LSWORD_FIRST | INTEGER_PACK_NATIVE | INTEGER_PACK_2COMP);
}
#[no_mangle]
pub unsafe extern "C" fn rb_big_unpack(buf: *const c_ulong, n: c_long) -> Value {
    rb_integer_unpack(buf as *const c_void, n as usize, 8, 0, INTEGER_PACK_LSWORD_FIRST | INTEGER_PACK_NATIVE | INTEGER_PACK_2COMP)
}

#[no_mangle]
pub unsafe extern "C" fn rb_num_zerodiv() -> ! {
    raise(vm().c.zero_division_error, "divided by 0")
}
#[no_mangle]
pub unsafe extern "C" fn rb_num_coerce_bin(a: Value, b: Value, op: ID) -> Value {
    let pair = ok(call(th(), b, intern("coerce"), &[a]));
    let x = ary_ref(pair)[0];
    let y = ary_ref(pair)[1];
    ok(call(th(), x, id2sym(op), &[y]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_num_coerce_cmp(a: Value, b: Value, op: ID) -> Value {
    match call(th(), b, intern("coerce"), &[a]) {
        Ok(pair) if is_array(pair) => ok(call(th(), ary_ref(pair)[0], id2sym(op), &[ary_ref(pair)[1]])),
        _ => {
            th().clear_pending();
            Value::NIL
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_num_coerce_relop(a: Value, b: Value, op: ID) -> Value {
    rb_num_coerce_bin(a, b, op)
}
#[no_mangle]
pub unsafe extern "C" fn rb_cmpint(v: Value, a: Value, b: Value) -> c_int {
    if v.is_nil() {
        let ia = ok(inspect_str(th(), a));
        let _ = ia;
        raise(vm().c.argument_error, &format!("comparison of {} with {} failed", class_name(class_of(a)), ok(inspect_str(th(), b))));
    }
    if v.is_fixnum() {
        return v.as_fixnum().signum() as c_int;
    }
    if ok(call(th(), v, intern(">"), &[Value::fixnum(0)])).truthy() {
        1
    } else if ok(call(th(), v, intern("<"), &[Value::fixnum(0)])).truthy() {
        -1
    } else {
        0
    }
}
#[no_mangle]
pub unsafe extern "C" fn rb_cmperr(a: Value, b: Value) -> ! {
    let d = if b.is_immediate() || is_float(b) { ok(inspect_str(th(), b)) } else { class_name(class_of(b)) };
    raise(vm().c.argument_error, &format!("comparison of {} with {} failed", class_name(class_of(a)), d))
}

// ---- Rational / Complex -------------------------------------------------------------
#[no_mangle]
pub unsafe extern "C" fn rb_rational_new(n: Value, d: Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("Rational"), &[n, d]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_rational_raw(n: Value, d: Value) -> Value {
    rb_rational_new(n, d)
}
#[no_mangle]
pub unsafe extern "C" fn rb_Rational(n: Value, d: Value) -> Value {
    rb_rational_new(n, d)
}
#[no_mangle]
pub unsafe extern "C" fn rb_rational_num(r: Value) -> Value {
    ok(call(th(), r, intern("numerator"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_rational_den(r: Value) -> Value {
    ok(call(th(), r, intern("denominator"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_flt_rationalize(f: Value) -> Value {
    ok(call(th(), f, intern("rationalize"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_flt_rationalize_with_prec(f: Value, p: Value) -> Value {
    ok(call(th(), f, intern("rationalize"), &[p]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_complex_new(r: Value, i: Value) -> Value {
    ok(call(th(), vm().c.kernel, intern("Complex"), &[r, i]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_complex_raw(r: Value, i: Value) -> Value {
    rb_complex_new(r, i)
}
#[no_mangle]
pub unsafe extern "C" fn rb_Complex(r: Value, i: Value) -> Value {
    rb_complex_new(r, i)
}
#[no_mangle]
pub unsafe extern "C" fn rb_complex_real(c: Value) -> Value {
    ok(call(th(), c, intern("real"), &[]))
}
#[no_mangle]
pub unsafe extern "C" fn rb_complex_imag(c: Value) -> Value {
    ok(call(th(), c, intern("imaginary"), &[]))
}
