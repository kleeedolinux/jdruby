//! Integer (fixnum/bignum) and Float helpers shared by the operator slow
//! paths and the core Numeric classes.
use crate::*;
use num_bigint::BigInt;
use num_integer::Integer as _;
use num_traits::{Signed, ToPrimitive, Zero};

/// Ruby's numeric coercion protocol. Comparison can decline coercion by
/// returning nil. Any other successful coercion must return a pair.
pub fn numeric_coerce(th: &mut Thread, a: Value, b: Value, op: Value, comparison: bool) -> R {
    match check_funcall(th, b, sym::COERCE, &[a])? {
        Some(pair) if is_array(pair) && ary_ref(pair).len() == 2 => {
            let (x, y) = (ary_ref(pair)[0], ary_ref(pair)[1]);
            call(th, x, op, &[y])
        }
        Some(pair) if !comparison || !pair.is_nil() => Err(th.type_error("coerce must return [x, y]")),
        _ if comparison => Ok(Value::NIL),
        _ => {
            let kind = if !b.is_heap() || is_symbol(b) || is_float(b) { inspect_str(th, b)? } else { class_name(obj_class(b)) };
            Err(th.type_error(format!("{kind} can't be coerced into {}", class_name(obj_class(a)))))
        }
    }
}
pub fn comparison_error(th: &mut Thread, a: Value, b: Value) -> Exc {
    let kind = if !b.is_heap() || is_float(b) || is_bignum(b) {
        match inspect_str(th, b) {
            Ok(s) => s,
            Err(e) => return e,
        }
    } else {
        class_name(obj_class(b))
    };
    th.arg_error(format!("comparison of {} with {kind} failed", class_name(obj_class(a))))
}

pub fn int_from_big(n: BigInt) -> Value {
    if let Some(i) = n.to_i64() {
        if Value::fixable(i) {
            return Value::fixnum(i);
        }
    }
    let v = alloc_raw(std::mem::size_of::<RBignum>(), Kind::Bignum, vm().c.integer);
    unsafe { std::ptr::write(&mut rbig(v).n, n) };
    freeze(v)
}
#[inline]
pub fn int_from_i128(i: i128) -> Value {
    if i >= FIXNUM_MIN as i128 && i <= FIXNUM_MAX as i128 {
        Value::fixnum(i as i64)
    } else {
        int_from_big(BigInt::from(i))
    }
}
#[inline]
pub fn int_from_i64(i: i64) -> Value {
    if Value::fixable(i) { Value::fixnum(i) } else { int_from_big(BigInt::from(i)) }
}
/// Integer value as BigInt (caller checked `is_integer`).
pub fn big_of(v: Value) -> BigInt {
    if v.is_fixnum() { BigInt::from(v.as_fixnum()) } else { rbig(v).n.clone() }
}
pub fn int_to_f64(v: Value) -> f64 {
    if v.is_fixnum() { v.as_fixnum() as f64 } else { rbig(v).n.to_f64().unwrap_or(f64::NAN) }
}
pub fn int_to_i64(v: Value) -> Option<i64> {
    if v.is_fixnum() { Some(v.as_fixnum()) } else if is_bignum(v) { rbig(v).n.to_i64() } else { None }
}
pub fn int_is_neg(v: Value) -> bool {
    if v.is_fixnum() { v.as_fixnum() < 0 } else { rbig(v).n.is_negative() }
}
pub fn int_is_zero(v: Value) -> bool {
    v.is_fixnum() && v.as_fixnum() == 0
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IntOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

/// Integer op Integer (both operands Integer). Raises ZeroDivisionError.
pub fn int_binop(th: &mut Thread, op: IntOp, a: Value, b: Value) -> R {
    if a.is_fixnum() && b.is_fixnum() {
        let (x, y) = (a.as_fixnum() as i128, b.as_fixnum() as i128);
        return Ok(int_from_i128(match op {
            IntOp::Add => x + y,
            IntOp::Sub => x - y,
            IntOp::Mul => x * y,
            IntOp::Div | IntOp::Mod => {
                if y == 0 {
                    return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
                }
                let (q, r) = (x.div_euclid(y), x.rem_euclid(y));
                // floor semantics
                let (q, r) = if r != 0 && y < 0 { (q - 1, r + y) } else { (q, r) };
                if op == IntOp::Div { q } else { r }
            }
        }));
    }
    let (x, y) = (big_of(a), big_of(b));
    Ok(int_from_big(match op {
        IntOp::Add => x + y,
        IntOp::Sub => x - y,
        IntOp::Mul => x * y,
        IntOp::Div | IntOp::Mod => {
            if y.is_zero() {
                return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
            }
            let (q, r) = x.div_mod_floor(&y);
            if op == IntOp::Div { q } else { r }
        }
    }))
}
pub fn int_cmp(a: Value, b: Value) -> std::cmp::Ordering {
    if a.is_fixnum() && b.is_fixnum() {
        a.as_fixnum().cmp(&b.as_fixnum())
    } else {
        big_of(a).cmp(&big_of(b))
    }
}
pub fn float_binop(op: IntOp, x: f64, y: f64) -> f64 {
    match op {
        IntOp::Add => x + y,
        IntOp::Sub => x - y,
        IntOp::Mul => x * y,
        IntOp::Div => x / y,
        IntOp::Mod => float_mod(x, y),
    }
}
pub fn float_mod(x: f64, y: f64) -> f64 {
    if y.is_infinite() && x.is_finite() {
        if x == 0.0 || (x > 0.0) == (y > 0.0) {
            return x;
        }
        return y;
    }
    let m = x % y;
    if m != 0.0 && (m < 0.0) != (y < 0.0) { m + y } else { m }
}
/// Numeric value as f64 for mixed arithmetic.
pub fn num_to_f64(v: Value) -> Option<f64> {
    if v.is_fixnum() {
        Some(v.as_fixnum() as f64)
    } else if is_float(v) {
        Some(float_val(v))
    } else if is_bignum(v) {
        Some(int_to_f64(v))
    } else {
        None
    }
}

/// Integer to string in `radix`.
pub fn int_to_s(v: Value, radix: u32) -> String {
    if v.is_fixnum() && radix == 10 {
        return v.as_fixnum().to_string();
    }
    big_of(v).to_str_radix(radix)
}
/// Parses an integer literal (underscores allowed, optional sign/prefix).
pub fn parse_int(s: &str, radix: u32) -> Option<BigInt> {
    let t: String = s.chars().filter(|&c| c != '_').collect();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, t.strip_prefix('+').unwrap_or(&t).to_string()),
    };
    let (radix, body) = if radix == 0 || radix == 16 && t.starts_with("0x") || radix == 2 && t.starts_with("0b") || radix == 8 && t.starts_with("0o") {
        let l = t.to_ascii_lowercase();
        if l.starts_with("0x") {
            (16, &t[2..])
        } else if l.starts_with("0b") {
            (2, &t[2..])
        } else if l.starts_with("0o") {
            (8, &t[2..])
        } else if l.starts_with("0d") {
            (10, &t[2..])
        } else if l.len() > 1 && l.starts_with('0') && radix == 0 {
            (8, &t[1..])
        } else {
            (if radix == 0 { 10 } else { radix }, &t[..])
        }
    } else {
        (radix, &t[..])
    };
    if body.is_empty() || !(2..=36).contains(&radix) {
        return None;
    }
    let n = BigInt::parse_bytes(body.as_bytes(), radix)?;
    Some(if neg { -n } else { n })
}

/// CRuby-identical `Float#to_s` (shortest round-trip digits).
pub fn float_to_s(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let e = format!("{:e}", f.abs());
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let decpt = exp + 1;
    let sign = if f < 0.0 { "-" } else { "" };
    let nd = digits.len() as i32;
    if decpt > 0 && decpt <= 15 {
        if nd <= decpt {
            format!("{}{}{}.0", sign, digits, "0".repeat((decpt - nd) as usize))
        } else {
            format!("{}{}.{}", sign, &digits[..decpt as usize], &digits[decpt as usize..])
        }
    } else if decpt <= 0 && decpt > -4 {
        format!("{}0.{}{}", sign, "0".repeat((-decpt) as usize), digits)
    } else {
        let frac = if nd > 1 { &digits[1..] } else { "0" };
        format!("{}{}.{}e{}{:02}", sign, &digits[..1], frac, if decpt - 1 < 0 { "-" } else { "+" }, (decpt - 1).abs())
    }
}

/// Converts a f64 known to be integral into an Integer.
pub fn f64_to_int(f: f64) -> Option<Value> {
    if !f.is_finite() {
        return None;
    }
    let t = f.trunc();
    if t.abs() < 9.0e15 {
        return Some(int_from_i64(t as i64));
    }
    use num_traits::FromPrimitive;
    BigInt::from_f64(t).map(int_from_big)
}
pub fn big_abs(v: Value) -> Value {
    if v.is_fixnum() { int_from_i128((v.as_fixnum() as i128).abs()) } else { int_from_big(rbig(v).n.abs()) }
}
