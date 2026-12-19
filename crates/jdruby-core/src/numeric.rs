//! Numeric, Integer, Float, Rational (basic) and Comparable.
use crate::util::*;
use jdruby_runtime::*;
use num_bigint::BigInt;
use num_integer::Integer as _;
use num_traits::{One, Signed, ToPrimitive, Zero, Pow};

// ---- Rational --------------------------------------------------------------------
/// yj9: inline payload (obj.rs InlinePayload): numerator and denominator as
/// Integer Values (fixnums for the common case: no allocation, no malloc).
#[derive(Clone)]
pub struct Rat {
    n: Value,
    d: Value,
}
impl Rat {
    pub fn num(&self) -> BigInt {
        big_of(self.n)
    }
    pub fn den(&self) -> BigInt {
        big_of(self.d)
    }
}
impl Payload for Rat {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        v.visit_slot(&mut self.n);
        v.visit_slot(&mut self.d);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(self.clone()))
    }
}
impl InlinePayload for Rat {
    const TAG: u8 = 2;
}
pub fn rat_make(n: BigInt, d: BigInt) -> Value {
    let (mut n, mut d) = (n, d);
    if d.is_negative() {
        n = -n;
        d = -d;
    }
    let g = n.gcd(&d);
    if !g.is_zero() && !g.is_one() {
        n /= &g;
        d /= &g;
    }
    // (a Bignum part stays live in a register / on the stack: conservative roots)
    let (n, d) = (int_from_big(n), int_from_big(d));
    freeze(inline_new(vm().c.rational, Kind::Rational, Rat { n, d }))
}
/// cpx3: `rat_make` for machine integers (`d != 0`): the same reduced, frozen
/// Rational without BigInt arithmetic (Time#subsec / #to_r on every log line).
pub fn rat_small(n: i64, d: i64) -> Value {
    if n == i64::MIN || d == i64::MIN {
        return rat_make(BigInt::from(n), BigInt::from(d));
    }
    let (mut n, mut d) = if d < 0 { (-n, -d) } else { (n, d) };
    let (mut a, mut b) = (n.unsigned_abs(), d as u64);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    if a > 1 {
        n /= a as i64;
        d /= a as i64;
    }
    freeze(inline_new(vm().c.rational, Kind::Rational, Rat { n: int_from_i64(n), d: int_from_i64(d) }))
}
pub fn rational_new(th: &mut Thread, n: Value, d: Value) -> R {
    let (n, d) = (big_of(expect_integer(th, n)?), big_of(expect_integer(th, d)?));
    if d.is_zero() {
        return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
    }
    Ok(rat_make(n, d))
}
fn rat_of(v: Value) -> Option<(BigInt, BigInt)> {
    if is_integer(v) {
        return Some((big_of(v), BigInt::one()));
    }
    typed::<Rat>(v).map(|r| (r.num(), r.den()))
}
fn rat_to_f(v: Value) -> f64 {
    let r = typed::<Rat>(v).unwrap();
    big_ratio_to_f64(&r.num(), &r.den())
}
/// n / d rounded to the nearest double (huge and tiny quotients included).
pub fn big_ratio_to_f64(n: &BigInt, d: &BigInt) -> f64 {
    if let (Some(x), Some(y)) = (n.to_i64(), d.to_i64()) {
        if x.unsigned_abs() < (1u64 << 53) && y.unsigned_abs() < (1u64 << 53) {
            return x as f64 / y as f64;
        }
    }
    if d.is_zero() {
        return if n.is_zero() { f64::NAN } else if n.is_negative() { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    if n.is_zero() {
        return 0.0;
    }
    let neg = n.is_negative() != d.is_negative();
    let (n, d) = (n.abs(), d.abs());
    // scale so the integer quotient has 65..66 bits, keep a sticky bit for the rest
    let k = n.bits() as i64 - d.bits() as i64;
    let sh = 65 - k;
    let (num, den) = if sh >= 0 { (n << (sh as usize), d) } else { (n, d << ((-sh) as usize)) };
    let (q, rem) = num.div_rem(&den);
    let mut q = q.to_u128().unwrap_or(0);
    if !rem.is_zero() {
        q |= 1;
    }
    // q * 2^-sh; reduce q to 54 bits with round-half-even
    let qb = 128 - q.leading_zeros() as i64;
    let mut e = -sh;
    let mut extra = qb - 54;
    // subnormal results keep fewer bits
    let min_e = -1074i64;
    if e + extra < min_e {
        extra = min_e - e;
    }
    if extra > 0 {
        let ex = extra as u32;
        let half = 1u128 << (ex - 1);
        let low = q & ((1u128 << ex) - 1);
        let mut m = q >> ex;
        if low > half || (low == half && m & 1 == 1) {
            m += 1;
        }
        q = m;
        e += extra;
    }
    let mut f = q as f64;
    // apply 2^e in steps (avoid intermediate overflow/underflow)
    while e > 0 {
        let s = e.min(1000);
        f *= 2f64.powi(s as i32);
        e -= s;
    }
    while e < 0 {
        let s = (-e).min(1000);
        f /= 2f64.powi(s as i32);
        e += s;
    }
    if neg { -f } else { f }
}
fn rat_binop(th: &mut Thread, a: Value, b: Value, op: char) -> R {
    if is_float(b) {
        let x = rat_to_f(a);
        let y = float_val(b);
        return Ok(float_new(match op {
            '+' => x + y,
            '-' => x - y,
            '*' => x * y,
            _ => x / y,
        }));
    }
    let (an, ad) = rat_of(a).unwrap();
    let (bn, bd) = match rat_of(b) {
        Some(x) => x,
        None => return coerce_bin(th, a, b, intern(&op.to_string())),
    };
    Ok(match op {
        '+' => rat_make(an * &bd + bn * &ad, ad * bd),
        '-' => rat_make(an * &bd - bn * &ad, ad * bd),
        '*' => rat_make(an * bn, ad * bd),
        _ => {
            if bn.is_zero() {
                return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
            }
            rat_make(an * bd, ad * bn)
        }
    })
}
fn rat_cmp(a: Value, b: Value) -> Option<std::cmp::Ordering> {
    if is_float(b) {
        return rat_to_f(a).partial_cmp(&float_val(b));
    }
    let (an, ad) = rat_of(a)?;
    let (bn, bd) = rat_of(b)?;
    Some((an * bd).cmp(&(bn * ad)))
}

// ---- coercion -------------------------------------------------------------------------
pub fn coerce_bin(th: &mut Thread, a: Value, b: Value, name: Value) -> R {
    numeric_coerce(th, a, b, name, false)
}
fn coerce_cmp(th: &mut Thread, a: Value, b: Value, name: Value) -> R {
    let result = numeric_coerce(th, a, b, name, true)?;
    if result.is_nil() {
        return Err(comparison_error(th, a, b));
    }
    Ok(result)
}

// ---- Integer ---------------------------------------------------------------------------
fn int_arith(th: &mut Thread, a: Value, b: Value, op: IntOp, name: Value) -> R {
    if is_integer(b) {
        return int_binop(th, op, a, b);
    }
    if is_float(b) {
        let y = float_val(b);
        if op == IntOp::Mod && y == 0.0 {
            return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
        }
        return Ok(float_new(float_binop(op, int_to_f64(a), y)));
    }
    if typed::<Rat>(b).is_some() {
        let ra = rat_make(big_of(a), BigInt::one());
        let c = match op {
            IntOp::Add => '+',
            IntOp::Sub => '-',
            IntOp::Mul => '*',
            _ => '/',
        };
        return rat_binop(th, ra, b, c);
    }
    coerce_bin(th, a, b, name)
}
fn i_add(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    int_arith(th, s, a[0], IntOp::Add, sym::PLUS)
}
fn i_sub(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    int_arith(th, s, a[0], IntOp::Sub, sym::MINUS)
}
fn i_mul(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    int_arith(th, s, a[0], IntOp::Mul, sym::MUL)
}
fn i_div(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    int_arith(th, s, a[0], IntOp::Div, sym::DIV)
}
fn i_mod(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    int_arith(th, s, a[0], IntOp::Mod, sym::MOD)
}
fn i_pow(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let e = a[0];
    if is_float(e) {
        let (x, y) = (int_to_f64(s), float_val(e));
        // a negative base to a non-integral power is Complex (rb_dbl_complex_new_polar_pi)
        if x < 0.0 && y.fract() != 0.0 && y.is_finite() {
            let cx = const_get_own(vm().c.object, intern("Complex")).unwrap_or(Value::NIL);
            return call_str(th, cx, "polar", &[float_new((-x).powf(y)), float_new(std::f64::consts::PI * y)]);
        }
        return Ok(float_new(x.powf(y)));
    }
    if let Some(r) = typed::<Rat>(e) {
        // Integer ** Rational: an integral exponent stays exact, else the Float path
        // (a negative base then gives a Complex)
        if r.den() == BigInt::one() {
            let n = int_from_big(r.num());
            let v = i_pow(th, s, &[n], Value::NIL)?;
            return Ok(if is_integer(v) { rat_make(big_of(v), BigInt::one()) } else { v });
        }
        let f = float_new(rat_to_f(e));
        return i_pow(th, s, &[f], Value::NIL);
    }
    if !is_integer(e) {
        return coerce_bin(th, s, e, sym::POW);
    }
    if int_is_neg(e) {
        let d = i_pow(th, s, &[big_abs(e)], Value::NIL)?;
        if int_is_zero(d) {
            return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
        }
        return Ok(rat_make(BigInt::one(), big_of(d)));
    }
    if int_is_zero(e) {
        return Ok(Value::fixnum(1));
    }
    if s == Value::fixnum(1) || s == Value::fixnum(0) {
        return Ok(s);
    }
    if s == Value::fixnum(-1) {
        return Ok(Value::fixnum(if big_of(e).is_even() { 1 } else { -1 }));
    }
    let n = match int_to_i64(e) {
        Some(n) if n <= u32::MAX as i64 => n as u32,
        _ => return Err(th.arg_error("exponent is too large")),
    };
    if s.is_fixnum() {
        if let Some(r) = (s.as_fixnum() as i128).checked_pow(n) {
            return Ok(int_from_i128(r));
        }
    }
    let b = big_of(s);
    // the reference (3.4+) refuses results above 16 Gi bits instead of computing them
    let bits = b.bits() as u128 * n as u128;
    if bits > (16u128 << 30) {
        return Err(th.arg_error("exponent is too large"));
    }
    // powers of two: a shift instead of repeated squaring
    let mag = b.magnitude();
    if mag.count_ones() == 1 {
        let sh = (mag.bits() - 1) * n as u64;
        let r = BigInt::one() << sh;
        return Ok(int_from_big(if b.is_negative() && n % 2 == 1 { -r } else { r }));
    }
    Ok(int_from_big(Pow::pow(b, n)))
}
fn i_pow_mod(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    check_args(th, a, 1, 2)?;
    if a.len() == 1 {
        return i_pow(th, s, a, b);
    }
    if !is_integer(a[0]) || !is_integer(a[1]) {
        return Err(th.type_error("Integer#pow() 2nd argument not allowed unless all arguments are integers"));
    }
    let (e, m) = (a[0], a[1]);
    if int_is_neg(e) {
        return Err(th.range_error("Integer#pow() 1st argument cannot be negative when 2nd argument specified"));
    }
    let mb = big_of(m);
    if mb.is_zero() {
        return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
    }
    let r = big_of(s).modpow(&big_of(e), &mb.abs());
    let r = if mb.is_negative() && !r.is_zero() { r + mb } else { r };
    Ok(int_from_big(r))
}
fn i_cmp_op(th: &mut Thread, s: Value, b: Value, name: Value, f: fn(std::cmp::Ordering) -> bool) -> R {
    if is_integer(b) {
        return Ok(bool_v(f(int_cmp(s, b))));
    }
    if is_float(b) {
        return Ok(match int_float_cmp(s, float_val(b)) {
            Some(o) => bool_v(f(o)),
            None => Value::FALSE,
        });
    }
    if typed::<Rat>(b).is_some() {
        let ra = rat_make(big_of(s), BigInt::one());
        return Ok(rat_cmp(ra, b).map_or(Value::FALSE, |o| bool_v(f(o))));
    }
    coerce_cmp(th, s, b, name)
}
/// Exact Integer <=> Float (bignum.c rb_integer_float_cmp): no rounding of
/// the integer to a double; None for NaN.
fn int_float_cmp(s: Value, f: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering::*;
    if f.is_nan() {
        return None;
    }
    if f.is_infinite() {
        return Some(if f > 0.0 { Less } else { Greater });
    }
    if s.is_fixnum() && s.as_fixnum().unsigned_abs() < (1u64 << 53) {
        return (s.as_fixnum() as f64).partial_cmp(&f); // exact in f64
    }
    let t = f.trunc();
    let ti = num_traits::FromPrimitive::from_f64(t).unwrap_or_else(BigInt::zero);
    match big_of(s).cmp(&ti) {
        Equal => (0.0).partial_cmp(&(f - t)),
        o => Some(o),
    }
}
fn i_cmp(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let b = a[0];
    if is_integer(b) {
        return Ok(Value::fixnum(int_cmp(s, b) as i64));
    }
    if is_float(b) {
        return Ok(match int_float_cmp(s, float_val(b)) {
            Some(o) => Value::fixnum(o as i64),
            None => Value::NIL,
        });
    }
    if typed::<Rat>(b).is_some() {
        let ra = rat_make(big_of(s), BigInt::one());
        return Ok(rat_cmp(ra, b).map_or(Value::NIL, |o| Value::fixnum(o as i64)));
    }
    // rb_num_coerce_cmp: coerce errors propagate, a non-pair result gives nil
    if b.is_heap() && !is_string(b) {
        if let Some(pair) = call_opt(th, b, sym::COERCE, &[s])? {
            if is_array(pair) && ary(pair).len() == 2 {
                let (x, y) = (ary(pair)[0], ary(pair)[1]);
                return call(th, x, sym::CMP, &[y]);
            }
        }
    }
    Ok(Value::NIL)
}
fn num_eq(th: &mut Thread, s: Value, b: Value) -> R<bool> {
    if is_integer(s) && is_integer(b) {
        return Ok(int_cmp(s, b).is_eq());
    }
    // Integer vs Float: exact comparison (rb_integer_float_eq), no rounding of the bignum
    if is_integer(s) && is_float(b) {
        return Ok(int_float_cmp(s, float_val(b)).is_some_and(|o| o.is_eq()));
    }
    if is_float(s) && is_integer(b) {
        return Ok(int_float_cmp(b, float_val(s)).is_some_and(|o| o.is_eq()));
    }
    if let (Some(x), Some(y)) = (num_to_f64(s), num_to_f64(b)) {
        if is_float(s) || is_float(b) {
            return Ok(x == y);
        }
    }
    if typed::<Rat>(s).is_some() {
        return Ok(rat_cmp(s, b).is_some_and(|o| o.is_eq()));
    }
    if typed::<Rat>(b).is_some() {
        return Ok(rat_cmp(b, s).is_some_and(|o| o.is_eq()));
    }
    if b.is_heap() && !is_string(b) && !is_array(b) && !is_hash(b) && b != s {
        return Ok(call(th, b, sym::EQ, &[s])?.truthy());
    }
    Ok(false)
}
fn n_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(num_eq(th, s, a[0])?))
}
fn bitop(th: &mut Thread, s: Value, b: Value, op: char) -> R {
    if !is_integer(b) {
        if is_float(b) {
            return Err(th.type_error("can't convert Float into Integer for bitwise arithmetic"));
        }
        return coerce_bin(th, s, b, intern(&op.to_string()));
    }
    if s.is_fixnum() && b.is_fixnum() {
        let (x, y) = (s.as_fixnum(), b.as_fixnum());
        return Ok(Value::fixnum(match op {
            '&' => x & y,
            '|' => x | y,
            _ => x ^ y,
        }));
    }
    let (x, y) = (big_of(s), big_of(b));
    Ok(int_from_big(match op {
        '&' => x & y,
        '|' => x | y,
        _ => x ^ y,
    }))
}
fn shift(th: &mut Thread, s: Value, b: Value, left: bool) -> R {
    let b = expect_integer(th, b)?;
    if !b.is_fixnum() {
        // bignum width: shifting right by it leaves 0 / -1; left only works on 0
        let neg_width = big_of(b).is_negative();
        let eff_left = if neg_width { !left } else { left };
        let neg = if s.is_fixnum() { s.as_fixnum() < 0 } else { big_of(s).is_negative() };
        let zero = s.is_fixnum() && s.as_fixnum() == 0;
        if !eff_left || zero {
            return Ok(Value::fixnum(if neg { -1 } else { 0 }));
        }
        return Err(th.range_error("shift width too big"));
    }
    let n = b.as_fixnum();
    let zero = s.is_fixnum() && s.as_fixnum() == 0;
    if zero {
        return Ok(s);
    }
    let left = if n < 0 { !left } else { left };
    let n = n.unsigned_abs();
    if left {
        if s.is_fixnum() && n < 62 {
            let r = (s.as_fixnum() as i128) << n;
            return Ok(int_from_i128(r));
        }
        if n > 1 << 26 {
            return Err(th.range_error("shift width too big"));
        }
        Ok(int_from_big(big_of(s) << n as usize))
    } else {
        if s.is_fixnum() {
            return Ok(Value::fixnum(if n >= 64 { if s.as_fixnum() < 0 { -1 } else { 0 } } else { s.as_fixnum() >> n }));
        }
        let x = big_of(s);
        let r = if x.is_negative() { -((-x - 1u32) >> n as usize) - 1u32 } else { x >> n as usize };
        Ok(int_from_big(r))
    }
}
fn floor_shr(x: &BigInt, n: usize) -> BigInt {
    if x.is_negative() { -((-x - 1u32) >> n) - 1u32 } else { x >> n }
}
/// int[i, len] / int[range]: (int >> i) & ((1 << len) - 1)
fn bit_slice(th: &mut Thread, s: Value, beg: i64, len: Option<i64>) -> R {
    let x = big_of(s);
    let shifted = if beg >= 0 { floor_shr(&x, beg as usize) } else { x << (-beg) as usize };
    match len {
        None => Ok(int_from_big(shifted)),
        Some(l) if l < 0 => { let _ = th; Ok(int_from_big(shifted)) }
        Some(l) => Ok(int_from_big(shifted & ((BigInt::one() << l as usize) - 1u32))),
    }
}
fn i_aref(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.is_empty() || a.len() > 2 {
        return Err(raise_argc(th, a.len(), 1, 2));
    }
    if a.len() == 2 {
        let (b, l) = (expect_int(th, a[0])?, expect_int(th, a[1])?);
        return bit_slice(th, s, b, Some(l));
    }
    if is_range(a[0]) {
        let r = rrange(a[0]);
        let (rb, re, ex) = (r.beg, r.end, r.excl);
        if rb.is_nil() {
            // beginless: only valid when all the selected low bits are zero
            let e = expect_int(th, re)? + if ex { 0 } else { 1 };
            let low = bit_slice(th, s, 0, Some(e.max(0)))?;
            if low != Value::fixnum(0) {
                return Err(th.arg_error("The beginless range for Integer#[] results in infinity"));
            }
            return Ok(Value::fixnum(0));
        }
        let b = expect_int(th, rb)?;
        if re.is_nil() {
            return bit_slice(th, s, b, None);
        }
        let er = expect_int(th, re)?;
        let e = er + if ex { 0 } else { 1 };
        // an upper bound below the lower one is ignored (5328[0..-1] == 5328)
        if e < b || er < b {
            return bit_slice(th, s, b, None);
        }
        return bit_slice(th, s, b, Some(e - b));
    }
    // a bignum (or huge Float) index is past every bit: 0, or 1 for negative self
    let idx = if is_float(a[0]) {
        let f = float_val(a[0]);
        if f.abs() >= 9.2e18 { if f < 0.0 { return Ok(Value::fixnum(0)); } return Ok(Value::fixnum(int_is_neg(s) as i64)); }
        Value::fixnum(f.trunc() as i64)
    } else {
        expect_integer(th, a[0])?
    };
    if !idx.is_fixnum() {
        return Ok(Value::fixnum(if int_is_neg(idx) { 0 } else { int_is_neg(s) as i64 }));
    }
    let n = idx.as_fixnum();
    if n < 0 {
        return Ok(Value::fixnum(0));
    }
    let x = big_of(s);
    let r = if x.is_negative() { (-((-x - 1u32) >> n as usize) - 1u32) & BigInt::one() } else { (x >> n as usize) & BigInt::one() };
    Ok(int_from_big(r))
}
fn i_to_s(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let base = if a.is_empty() { 10 } else { expect_int(th, a[0])? };
    if !(2..=36).contains(&base) {
        return Err(th.arg_error(format!("invalid radix {}", base)));
    }
    let st = str_from(int_to_s(s, base as u32));
    set_kbits(st, ENC_ASCII);
    Ok(st)
}
/// Integer#chr (numeric.c int_chr + rb_enc_uint_chr).
fn i_chr(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a.len() > 1 {
        return Err(raise_argc(th, a.len(), 0, 1isize));
    }
    if !s.is_fixnum() {
        return Err(th.range_error("bignum out of char range"));
    }
    let n = s.as_fixnum();
    if !(0..=u32::MAX as i64).contains(&n) {
        return Err(th.range_error(format!("{} out of char range", n)));
    }
    let i = n as u32;
    let enc = match a.first() {
        Some(&e) => crate::string::enc_from_value(th, e)?,
        None => {
            if i > 0xff {
                let di = call(th, vm().c.encoding, intern("default_internal"), &[])?;
                if di.is_nil() {
                    return Err(th.range_error(format!("{} out of char range", i)));
                }
                crate::string::enc_from_value(th, di)?
            } else {
                return Ok(str_from_vec(vec![i as u8], if i < 0x80 { ENC_ASCII } else { ENC_BINARY }));
            }
        }
    };
    let name = crate::string::enc_info(enc).name;
    let invalid = |th: &mut Thread| th.range_error(format!("invalid codepoint 0x{:X} in {}", i, name));
    let b: Vec<u8> = match name {
        // compat12: CESU-8 writes a supplementary character as two 3-byte surrogates
        "CESU-8" if (0x10000..=0x10ffff).contains(&i) => {
            let v = i - 0x10000;
            let mut out = Vec::with_capacity(6);
            for s in [0xD800 + (v >> 10), 0xDC00 + (v & 0x3ff)] {
                out.extend_from_slice(&[0xE0 | (s >> 12) as u8, 0x80 | ((s >> 6) & 0x3f) as u8, 0x80 | (s & 0x3f) as u8]);
            }
            out
        }
        "UTF-8" | "UTF8-MAC" | "CESU-8" => match char::from_u32(i) {
            Some(c) => c.to_string().into_bytes(),
            None if i > 0x10ffff => return Err(th.range_error(format!("{} out of char range", i))),
            None => return Err(invalid(th)),
        },
        "US-ASCII" => {
            if i >= 0x80 {
                return Err(invalid(th));
            }
            vec![i as u8]
        }
        "UTF-16BE" | "UTF-16LE" | "UTF-32BE" | "UTF-32LE" => {
            let Some(c) = char::from_u32(i) else { return Err(invalid(th)) };
            let mut v = vec![];
            if name.starts_with("UTF-32") {
                v.extend_from_slice(&if name.ends_with("BE") { i.to_be_bytes() } else { i.to_le_bytes() });
            } else {
                let mut u = [0u16; 2];
                for w in c.encode_utf16(&mut u) {
                    v.extend_from_slice(&if name.ends_with("BE") { w.to_be_bytes() } else { w.to_le_bytes() });
                }
            }
            v
        }
        _ => {
            let multi = matches!(
                name,
                "EUC-JP" | "Shift_JIS" | "Windows-31J" | "EUC-KR" | "EUC-TW" | "Big5" | "GBK" | "GB18030" | "GB2312" | "CP949" | "CP51932" | "eucJP-ms" | "EUC-JIS-2004"
            );
            if !multi {
                if i > 0xff {
                    return Err(th.range_error(format!("{} out of char range", i)));
                }
                vec![i as u8]
            } else {
                let v: Vec<u8> = i.to_be_bytes().iter().copied().skip_while(|&x| x == 0).collect();
                let v = if v.is_empty() { vec![0] } else { v };
                // a lead byte alone, or an ASCII byte with trail bytes, is no character
                if (v.len() == 1 && v[0] >= 0x80 && name != "Shift_JIS" && name != "Windows-31J") || (v.len() > 1 && v[0] < 0x80) {
                    return Err(invalid(th));
                }
                let r = str_from_vec(v.clone(), enc);
                if !call(th, r, intern("valid_encoding?"), &[])?.truthy() {
                    return Err(invalid(th));
                }
                v
            }
        }
    };
    Ok(str_from_vec(b, enc))
}
fn i_times(th: &mut Thread, s: Value, _a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "times", &[]);
    if s.is_fixnum() {
        let n = s.as_fixnum();
        let mut i = 0;
        while i < n {
            yield1(th, b, Value::fixnum(i))?;
            i += 1;
        }
    }
    Ok(s)
}
fn i_upto(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "upto", a);
    if s.is_fixnum() && a[0].is_fixnum() {
        let (mut i, e) = (s.as_fixnum(), a[0].as_fixnum());
        while i <= e {
            yield1(th, b, fix(i))?;
            i += 1;
        }
        return Ok(s);
    }
    // int_upto generic path: `i > to` decides (Float ends, bignums, errors)
    let mut i = s;
    while !call(th, i, sym::GT, &[a[0]])?.truthy() {
        yield1(th, b, i)?;
        i = int_binop(th, IntOp::Add, i, Value::fixnum(1))?;
    }
    Ok(s)
}
fn i_downto(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "downto", a);
    if s.is_fixnum() && a[0].is_fixnum() {
        let (mut i, e) = (s.as_fixnum(), a[0].as_fixnum());
        while i >= e {
            yield1(th, b, fix(i))?;
            i -= 1;
        }
        return Ok(s);
    }
    let mut i = s;
    while !call(th, i, sym::LT, &[a[0]])?.truthy() {
        yield1(th, b, i)?;
        i = int_binop(th, IntOp::Sub, i, Value::fixnum(1))?;
    }
    Ok(s)
}
fn n_step(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let mut lim = arg(&a, 0);
    let mut st = if a.len() > 1 { a[1] } else { Value::fixnum(1) };
    if let Some(v) = kw_get(th, kw, "by")? {
        if a.len() > 1 {
            return Err(th.arg_error("step is given twice"));
        }
        st = v;
    }
    if let Some(v) = kw_get(th, kw, "to")? {
        if !a.is_empty() {
            return Err(th.arg_error("to is given twice"));
        }
        lim = v;
    }
    let num_step = is_a(st, vm().c.numeric);
    if b.is_nil() {
        if !num_step {
            // (lim, step) positionally; Enumerator#size checks the step (enumerator.rs e_size)
            return crate::enumerator::make_enum(th, s, intern("step"), vec![lim, st], Value::NIL);
        }
        if num_to_f64(st) == Some(0.0) && !is_float(st) {
            return Err(th.arg_error("step can't be 0"));
        }
        let q = crate::enumerator::arith_seq(s, lim, st, false, false);
        return Ok(if a.len() < 2 && kw.is_none() { crate::enumerator::arith_seq_nostep(q) } else { q });
    }
    if num_step && (is_float(s) || is_float(lim) || is_float(st)) {
        let (x, step) = (expect_f64(th, s)?, expect_f64(th, st)?);
        if step == 0.0 {
            return Err(th.arg_error("step can't be 0"));
        }
        let e = if lim.is_nil() { if step > 0.0 { f64::INFINITY } else { f64::NEG_INFINITY } } else { expect_f64(th, lim)? };
        float_step(th, x, e, step, false, b)?;
        return Ok(s);
    }
    if s.is_fixnum() && st.is_fixnum() && (lim.is_nil() || lim.is_fixnum()) {
        let step = st.as_fixnum();
        if step == 0 {
            return Err(th.arg_error("step can't be 0"));
        }
        let mut i = s.as_fixnum();
        if lim.is_nil() {
            loop {
                yield1(th, b, fix(i))?;
                i += step;
            }
        }
        let e = lim.as_fixnum();
        while if step > 0 { i <= e } else { i >= e } {
            yield1(th, b, fix(i))?;
            i = match i.checked_add(step) {
                Some(n) => n,
                None => break,
            };
        }
        return Ok(s);
    }
    // generic numerics (bignums, Rational, ...): CRuby num_step
    let zero = fix(0);
    let neg = call_str(th, st, "<", &[zero])?.truthy();
    if call_str(th, st, "==", &[zero])?.truthy() {
        return Err(th.arg_error("step can't be 0"));
    }
    let cmp = if neg { "<" } else { ">" };
    let mut i = s;
    loop {
        if !lim.is_nil() && call_str(th, i, cmp, &[lim])?.truthy() {
            break;
        }
        yield1(th, b, i)?;
        i = call_str(th, i, "+", &[st])?;
    }
    Ok(s)
}
/// CRuby ruby_float_step: number of values, error-compensated.
pub fn float_step_size(beg: f64, end: f64, unit: f64, excl: bool) -> f64 {
    let n = (end - beg) / unit;
    let mut err = (beg.abs() + end.abs() + (end - beg).abs()) / unit.abs() * f64::EPSILON;
    if unit.is_infinite() {
        return if (unit > 0.0 && beg <= end) || (unit < 0.0 && beg >= end) { 1.0 } else { 0.0 };
    }
    if unit == 0.0 {
        return f64::INFINITY;
    }
    if err > 0.5 {
        err = 0.5;
    }
    if excl {
        if n <= 0.0 {
            return 0.0;
        }
        let mut n = if n < 1.0 { 0.0 } else { (n - err).floor() };
        let d = (n + 1.0) * unit + beg;
        if (beg < end && d < end) || (beg > end && d > end) {
            n += 1.0;
        }
        n + 1.0
    } else {
        if n < 0.0 {
            return 0.0;
        }
        let mut n = (n + err).floor();
        let d = (n + 1.0) * unit + beg;
        if (beg < end && d <= end) || (beg > end && d >= end) {
            n += 1.0;
        }
        n + 1.0
    }
}
pub fn float_step(th: &mut Thread, beg: f64, end: f64, unit: f64, excl: bool, b: Value) -> R<()> {
    let n = float_step_size(beg, end, unit, excl);
    if unit.is_infinite() {
        if n > 0.0 {
            yield1(th, b, float_new(beg))?;
        }
        return Ok(());
    }
    if unit == 0.0 {
        loop {
            yield1(th, b, float_new(beg))?;
        }
    }
    let mut i = 0.0;
    while i < n {
        let mut d = i * unit + beg;
        if if unit >= 0.0 { end < d } else { d < end } {
            d = end;
        }
        yield1(th, b, float_new(d))?;
        i += 1.0;
    }
    Ok(())
}
fn i_divmod(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if is_float(a[0]) {
        return f_divmod(th, float_new(int_to_f64(s)), a, Value::NIL);
    }
    let q = int_arith(th, s, a[0], IntOp::Div, sym::DIV)?;
    let r = int_arith(th, s, a[0], IntOp::Mod, sym::MOD)?;
    Ok(ary_new(vec![q, r]))
}
fn i_remainder(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if is_float(a[0]) {
        if float_val(a[0]) == 0.0 && !s.is_fixnum() {
            return Err(th.raise(vm().c.zero_division_error, "divided by 0")); // bignum.c rb_big_remainder
        }
        return Ok(float_new(int_to_f64(s) % float_val(a[0])));
    }
    let y = expect_integer(th, a[0])?;
    if int_is_zero(y) {
        return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
    }
    Ok(int_from_big(big_of(s) % big_of(y)))
}
fn i_gcd(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !is_integer(a[0]) { return Err(th.type_error("not an integer")); }
    let y = a[0];
    Ok(int_from_big(big_of(s).gcd(&big_of(y))))
}
fn i_lcm(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if !is_integer(a[0]) { return Err(th.type_error("not an integer")); }
    let y = a[0];
    Ok(int_from_big(big_of(s).lcm(&big_of(y))))
}
fn i_digits(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let base = if a.is_empty() { 10 } else { expect_int(th, a[0])? };
    if int_is_neg(s) {
        return Err(th.raise(vm().c.math_domain_error(), "out of domain"));
    }
    if base < 2 {
        return Err(th.arg_error(format!("invalid radix {}", base)));
    }
    let mut x = big_of(s);
    let bb = BigInt::from(base);
    let out = ary_new(vec![]);
    if x.is_zero() {
        ary_push(out, Value::fixnum(0));
    }
    while !x.is_zero() {
        let (q, r) = x.div_rem(&bb);
        ary_push(out, int_from_big(r));
        x = q;
    }
    Ok(out)
}
fn int_round_digits(th: &mut Thread, s: Value, a: &[Value], mode: char) -> R {
    let (a, kw) = kwargs(th, a);
    let half = match kw_get(th, kw, "half")? {
        None => None,
        Some(v) if v.is_nil() => None,
        Some(v) => {
            let n = if v.is_static_sym() { sym_str(v).to_string() } else if is_string(v) { str_lossy(v) } else { String::from("?") };
            if !matches!(n.as_str(), "up" | "down" | "even") {
                return Err(th.arg_error(format!("invalid rounding mode: {}", n)));
            }
            Some(n)
        }
    };
    let nd = if a.is_empty() { 0 } else { expect_int(th, a[0])? };
    if nd > i32::MAX as i64 {
        return Err(th.range_error(format!("integer {} too big to convert to 'int'", nd)));
    }
    if nd >= 0 {
        return Ok(s);
    }
    if nd < i32::MIN as i64 {
        return Err(th.range_error(format!("integer {} too small to convert to 'int'", nd)));
    }
    // 10**-nd is far above |s|: round/truncate give 0 without building the power
    // (floor of a negative / ceil of a positive is the power itself and stays exact)
    let digits = (big_of(s).bits() as f64 * std::f64::consts::LOG10_2) as i64 + 2;
    if -nd > digits && (mode == 'r' || mode == 't' || (mode == 'f' && !int_is_neg(s)) || (mode == 'c' && int_is_neg(s))) {
        return Ok(Value::fixnum(0));
    }
    let p = Pow::pow(BigInt::from(10), (-nd) as u32);
    let x = big_of(s);
    let (q, r) = x.div_mod_floor(&p);
    let down = &q * &p;
    let r = match mode {
        'f' => down,
        'c' => if r.is_zero() { down } else { down + &p },
        't' => if x.is_negative() && !r.is_zero() { down + &p } else { down },
        _ => {
            let twice = &r * 2;
            if twice > p {
                down + &p
            } else if twice < p {
                down
            } else {
                // exact tie: down is below x, down+p above
                let away = if x.is_negative() { down.clone() } else { &down + &p };
                let toward = if x.is_negative() { &down + &p } else { down.clone() };
                match half.as_deref() {
                    Some("down") => toward,
                    Some("even") => {
                        if (&q % BigInt::from(2)).is_zero() { down } else { down + &p }
                    }
                    _ => away,
                }
            }
        }
    };
    Ok(int_from_big(r))
}
fn i_bit_length(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let x = big_of(s);
    let x = if x.is_negative() { -x - 1 } else { x };
    Ok(fix(x.bits() as i64))
}
fn i_sqrt(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let x = expect_integer(th, a[0])?;
    if int_is_neg(x) {
        return Err(th.raise(vm().c.math_domain_error(), "Numerical argument is out of domain - \"isqrt\""));
    }
    Ok(int_from_big(big_of(x).sqrt()))
}
fn i_coerce(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let o = a[0];
    if is_integer(o) {
        return Ok(ary_new(vec![o, s]));
    }
    // rb_num_coerce: Float(other) (Strings parse strictly), Float(self)
    let f = if is_string(o) {
        let fv = call_str(th, vm().main_obj, "Float", &[o])?;
        float_val(fv)
    } else {
        expect_f64(th, o)?
    };
    Ok(ary_new(vec![float_new(f), float_new(int_to_f64(s))]))
}
fn i_fdiv(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let b = a[0];
    if is_integer(b) {
        // exact quotient, rounded once (bignum.c big_fdiv)
        if int_is_zero(b) {
            return Ok(float_new(int_to_f64(s) / 0.0));
        }
        let lim = BigInt::from(1i64 << 53);
        let (x, y) = (big_of(s), big_of(b));
        if x.abs() < lim && y.abs() < lim {
            return Ok(float_new(int_to_f64(s) / int_to_f64(b)));
        }
        return Ok(float_new(rat_to_f(rat_make(x, y))));
    }
    if is_float(b) {
        return Ok(float_new(int_to_f64(s) / float_val(b)));
    }
    if typed::<Rat>(b).is_some() || !b.is_heap() {
        let y = expect_f64(th, b)?;
        return Ok(float_new(int_to_f64(s) / y));
    }
    coerce_bin(th, s, b, intern("fdiv"))
}
fn i_ceildiv(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let y = expect_integer(th, a[0])?;
    let neg_s = int_binop(th, IntOp::Sub, Value::fixnum(0), s)?;
    let q = int_binop(th, IntOp::Div, neg_s, y)?;
    int_binop(th, IntOp::Sub, Value::fixnum(0), q)
}


fn rat_round(th: &mut Thread, s: Value, a: &[Value], mode: char) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 0, 1)?;
    if a.first().is_some_and(|&v| !is_integer(v)) {
        return Err(th.type_error("not an integer"));
    }
    let half = match kw_get(th, kw, "half")? {
        Some(v) if !v.is_nil() => {
            let n = if v.is_static_sym() { sym_str(v).to_string() } else { str_lossy(v) };
            if !matches!(n.as_str(), "up" | "down" | "even") {
                return Err(th.arg_error(format!("invalid rounding mode: {}", n)));
            }
            n
        }
        _ => "up".into(),
    };
    let nd = if a.is_empty() { 0 } else { expect_int(th, a[0])? };
    let r = typed::<Rat>(s).unwrap();
    let p = Pow::pow(BigInt::from(10), nd.unsigned_abs() as u32);
    // x = num/den * 10^nd
    let (n, d) = if nd >= 0 { (&r.num() * &p, r.den()) } else { (r.num(), &r.den() * &p) };
    let (q, rem) = n.div_mod_floor(&d);
    let k = match mode {
        'f' => q,
        'c' => if rem.is_zero() { q } else { q + 1 },
        't' => if n.is_negative() && !rem.is_zero() { q + 1 } else { q },
        _ => {
            let twice = &rem * 2;
            if twice > d { q + 1 } else if twice < d { q } else {
                match half.as_str() {
                    "down" => if n.is_negative() { q + 1 } else { q },
                    "even" => if (&q % BigInt::from(2)).is_zero() { q } else { q + 1 },
                    _ => if n.is_negative() { q } else { q + 1 },
                }
            }
        }
    };
    if nd > 0 {
        return Ok(rat_make(k, p));
    }
    Ok(int_from_big(if nd < 0 { k * p } else { k }))
}
// ---- rationalize -----------------------------------------------------------------------
type Q = (BigInt, BigInt);
fn qn(n: BigInt, d: BigInt) -> Q {
    let g = n.gcd(&d);
    let (mut n, mut d) = if g.is_zero() { (n, d) } else { (n / &g, d / &g) };
    if d.is_negative() {
        n = -n;
        d = -d;
    }
    (n, d)
}
fn qsub(a: &Q, b: &Q) -> Q {
    qn(&a.0 * &b.1 - &b.0 * &a.1, &a.1 * &b.1)
}
fn qadd(a: &Q, b: &Q) -> Q {
    qn(&a.0 * &b.1 + &b.0 * &a.1, &a.1 * &b.1)
}
fn qlt(a: &Q, b: &Q) -> bool {
    &a.0 * &b.1 < &b.0 * &a.1
}
fn qceil(a: &Q) -> BigInt {
    -((-a.0.clone()).div_floor(&a.1))
}
fn qrecip(a: &Q) -> Q {
    qn(a.1.clone(), a.0.clone())
}
/// Simplest rational in [a, b] (CRuby nurat_rationalize_internal).
fn simplest(a: Q, b: Q) -> Q {
    if a.0.is_negative() && b.0.is_negative() || b.0.is_negative() && a.0.is_zero() {
        let (n, d) = simplest((-b.0, b.1), (-a.0, a.1));
        return (-n, d);
    }
    if !a.0.is_positive() {
        return (BigInt::zero(), BigInt::one());
    }
    let (mut a, mut b) = (a, b);
    let (mut p0, mut p1, mut q0, mut q1) = (BigInt::zero(), BigInt::one(), BigInt::one(), BigInt::zero());
    loop {
        let c = qceil(&a);
        if qlt(&(c.clone(), BigInt::one()), &b) || (c.clone(), BigInt::one()) == b {
            let p = &c * &p1 + &p0;
            let q = &c * &q1 + &q0;
            return qn(p, q);
        }
        let k: BigInt = c - 1;
        let p2 = &k * &p1 + &p0;
        let q2 = &k * &q1 + &q0;
        let kq = (k.clone(), BigInt::one());
        let t = qrecip(&qsub(&b, &kq));
        b = qrecip(&qsub(&a, &kq));
        a = t;
        p0 = p1;
        q0 = q1;
        p1 = p2;
        q1 = q2;
    }
}
fn f_exact(f: f64) -> Q {
    let bits = f.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i64;
    let mant = if exp == 0 { (bits & ((1 << 52) - 1)) << 1 } else { (bits & ((1 << 52) - 1)) | (1 << 52) };
    let e = exp - 1075;
    let m = BigInt::from(mant) * if f < 0.0 { -1 } else { 1 };
    if e >= 0 { (m << e as usize, BigInt::one()) } else { qn(m, BigInt::one() << (-e) as usize) }
}
fn num_to_q(th: &mut Thread, v: Value) -> R<Q> {
    if is_integer(v) {
        return Ok((big_of(v), BigInt::one()));
    }
    if is_float(v) {
        return Ok(f_exact(float_val(v)));
    }
    if let Some(r) = typed::<Rat>(v) {
        return Ok((r.num(), r.den()));
    }
    Err(th.type_error(format!("{} can't be coerced into Rational", class_name(obj_class(v)))))
}
fn rationalize_with(th: &mut Thread, x: Q, prec: Value) -> R {
    let e = num_to_q(th, prec)?;
    let e = (e.0.abs(), e.1);
    let a = qsub(&x, &e);
    let b = qadd(&x, &e);
    if a == b {
        return Ok(rat_make(x.0, x.1));
    }
    let (n, d) = simplest(a, b);
    Ok(rat_make(n, d))
}
fn f_rationalize(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let f = float_val(s);
    if !f.is_finite() {
        return Err(th.raise(vm().c.float_domain_error, float_to_s(f)));
    }
    if let Some(&p) = a.first() {
        return rationalize_with(th, f_exact(f), p);
    }
    if f == 0.0 {
        return Ok(rat_make(BigInt::zero(), BigInt::one()));
    }
    // frexp-style decode: f = m * 2^n with 53-bit m
    let x = f_exact(f);
    let (fr, mut n) = { let mut n = 0i64; let mut m = f.abs(); while m >= 1.0 { m /= 2.0; n += 1; } while m < 0.5 { m *= 2.0; n -= 1; } (m, n) };
    let _ = fr;
    n -= 53;
    if n >= 0 {
        return Ok(rat_make(x.0, x.1));
    }
    let m = (x.0.abs() << (-n) as usize) / &x.1;
    let den = BigInt::one() << (1 - n) as usize;
    let two_m = m * 2;
    let lo = qn(&two_m - 1, den.clone());
    let hi = qn(&two_m + 1, den);
    let (p, q) = if x.0.is_negative() { let (p, q) = simplest(lo, hi); (-p, q) } else { simplest(lo, hi) };
    Ok(rat_make(p, q))
}
fn r_rationalize(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 0, 1)?;
    let x = num_to_q(th, s)?;
    match a.first() {
        Some(&p) => rationalize_with(th, x, p),
        None => Ok(rat_make(x.0, x.1)),
    }
}

// ---- Float ---------------------------------------------------------------------------
fn f_arith(th: &mut Thread, s: Value, b: Value, op: IntOp, name: Value) -> R {
    let x = float_val(s);
    let y0 = num_to_f64(b).or_else(|| typed::<Rat>(b).map(|_| rat_to_f(b)));
    if op == IntOp::Mod && y0 == Some(0.0) {
        // flo_mod: a zero divisor raises (CRuby 4.0)
        return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
    }
    match num_to_f64(b) {
        Some(y) => Ok(float_new(float_binop(op, x, y))),
        None => {
            if typed::<Rat>(b).is_some() {
                return Ok(float_new(float_binop(op, x, rat_to_f(b))));
            }
            coerce_bin(th, s, b, name)
        }
    }
}
fn f_divmod(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let x = float_val(s);
    let y = expect_f64(th, a[0])?;
    if y == 0.0 {
        return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
    }
    let m = float_mod(x, y);
    let q = ((x - m) / y).round();
    // flodivmod + dbl2ival: a NaN / infinite quotient raises
    let qi = match f64_to_int(q) {
        Some(v) if q.is_finite() => v,
        _ => return Err(th.raise(vm().c.float_domain_error, float_to_s(q))),
    };
    Ok(ary_new(vec![qi, float_new(m)]))
}
fn f_cmp_op(th: &mut Thread, s: Value, b: Value, name: Value, f: fn(std::cmp::Ordering) -> bool) -> R {
    let x = float_val(s);
    // compat12: Float vs Integer is exact (rb_integer_float_cmp)
    if is_integer(b) {
        return Ok(match int_float_cmp(b, x) {
            Some(o) => bool_v(f(o.reverse())),
            None => Value::FALSE,
        });
    }
    match num_to_f64(b).or_else(|| typed::<Rat>(b).map(|_| rat_to_f(b))) {
        Some(y) => Ok(match x.partial_cmp(&y) {
            Some(o) => bool_v(f(o)),
            None => Value::FALSE,
        }),
        None => coerce_cmp(th, s, b, name),
    }
}
fn f_cmp(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let x = float_val(s);
    let b = a[0];
    if is_integer(b) {
        return Ok(match int_float_cmp(b, x) {
            Some(o) => Value::fixnum(-(o as i64)),
            None => Value::NIL,
        });
    }
    if let Some(y) = num_to_f64(b).or_else(|| typed::<Rat>(b).map(|_| rat_to_f(b))) {
        return Ok(match x.partial_cmp(&y) {
            Some(o) => Value::fixnum(o as i64),
            None => Value::NIL,
        });
    }
    // flo_cmp: an infinite self against an object answering #infinite?
    if x.is_infinite() && b.is_heap() {
        if let Some(i) = call_opt(th, b, intern("infinite?"), &[])? {
            if i.truthy() {
                let j = call(th, i, sym::CMP, &[Value::fixnum(0)])?;
                let j = if j.is_fixnum() { j.as_fixnum() } else { 0 };
                let r = if x > 0.0 { if j > 0 { 0 } else { 1 } } else if j < 0 { 0 } else { -1 };
                return Ok(Value::fixnum(r));
            }
            return Ok(Value::fixnum(if x > 0.0 { 1 } else { -1 }));
        }
    }
    if b.is_heap() && !is_string(b) {
        if let Some(pair) = call_opt(th, b, sym::COERCE, &[s])? {
            if is_array(pair) && ary(pair).len() == 2 {
                let (p, q) = (ary(pair)[0], ary(pair)[1]);
                return call(th, p, sym::CMP, &[q]);
            }
            return Err(th.type_error("coerce must return [x, y]"));
        }
    }
    Ok(Value::NIL)
}
fn float_to_int_checked(th: &mut Thread, f: f64) -> R {
    match f64_to_int(f) {
        Some(v) => Ok(v),
        None => Err(th.raise(vm().c.float_domain_error, float_to_s(f))),
    }
}
fn round_half_up(x: f64, s: f64) -> f64 {
    let xs = x * s;
    let r = xs.round();
    if s == 1.0 {
        return r;
    }
    // correct cases where x*s lost precision (CRuby's round_half_up check)
    if (r - xs).abs() == 0.5 {
        return r;
    }
    let back = r / s;
    let _ = back;
    r
}
/// float.c round_half_up / round_half_down / round_half_even (x scaled by s, unscaled result
/// is the returned value / s).
fn round_half(x: f64, s: f64, half: &str) -> f64 {
    let xs = x * s;
    let mut f = xs.round();
    if s == 1.0 && half == "up" {
        return f;
    }
    match half {
        "down" => {
            if x > 0.0 { if (f - 0.5) / s >= x { f -= 1.0; } } else if (f + 0.5) / s <= x { f += 1.0; }
        }
        _ => {
            if x > 0.0 { if (f + 0.5) / s <= x { f += 1.0; } } else if (f - 0.5) / s >= x { f -= 1.0; }
            if half == "even" && (f % 2.0) != 0.0 {
                // an exact tie goes to the even neighbour
                if x > 0.0 && (f - 0.5) / s == x { f -= 1.0; } else if x < 0.0 && (f + 0.5) / s == x { f += 1.0; }
            }
        }
    }
    f
}
fn float_round_overflow(nd: i64, binexp: i64) -> bool {
    nd >= 17 - (if binexp > 0 { binexp / 4 } else { binexp / 3 - 1 })
}
fn float_round_underflow(nd: i64, binexp: i64) -> bool {
    nd < -(if binexp > 0 { binexp / 3 + 1 } else { binexp / 4 })
}
fn frexp_exp(x: f64) -> i64 {
    if x == 0.0 || !x.is_finite() { return 0; }
    let b = x.abs().to_bits();
    let e = ((b >> 52) & 0x7ff) as i64;
    if e == 0 { (x.abs() * 2f64.powi(64)).log2().floor() as i64 + 1 - 64 } else { e - 1022 }
}
/// rb_flo_round_by_rational: exact rounding of x * 10**nd.
fn round_by_rational(x: f64, nd: i64, mode: char, half: &str) -> f64 {
    let (m, e) = { let b = x.to_bits(); let ex = ((b >> 52) & 0x7ff) as i64; let fr = (b & ((1u64 << 52) - 1)) as i64; if ex == 0 { (fr, -1074) } else { (fr | (1i64 << 52), ex - 1075) } };
    let sign = if x < 0.0 { -1 } else { 1 };
    let p10: BigInt = Pow::pow(BigInt::from(10), nd as u32);
    let (mut num, mut den) = (BigInt::from(m) * &p10, BigInt::one());
    if e >= 0 { num <<= e as usize; } else { den <<= (-e) as usize; }
    let q = &num / &den;
    let r = &num - &q * &den;
    let twice: BigInt = &r * BigInt::from(2);
    let up = match mode {
        'f' => sign < 0 && r != BigInt::from(0),
        'c' => sign > 0 && r != BigInt::from(0),
        't' => false,
        _ => match twice.cmp(&den) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => match half { "down" => false, "even" => (&q % 2) != BigInt::from(0), _ => true },
        },
    };
    let q = if up { q + 1 } else { q };
    let q = if sign < 0 { -q } else { q };
    rat_to_f(rat_make(q, p10))
}
fn f_round_common(th: &mut Thread, s: Value, a: &[Value], mode: char) -> R {
    let (a, kw) = kwargs(th, a);
    let x = float_val(s);
    let nd = if a.is_empty() { 0 } else if is_float(a[0]) { let f = float_val(a[0]); if !f.is_finite() || f.abs() > i32::MAX as f64 { return Err(th.range_error(format!("float {} out of range of integer", float_to_s(f)))); } f.trunc() as i64 } else { expect_int(th, a[0])? };
    let half = match kw_get(th, kw, "half")? {
        None => None,
        Some(v) if v.is_nil() => None,
        Some(v) => {
            let n = if v.is_static_sym() { sym_str(v).to_string() } else if is_string(v) { str_lossy(v) } else { let i = inspect_str(th, v)?; return Err(th.arg_error(format!("invalid rounding mode: {}", i))) };
            if !matches!(n.as_str(), "up" | "down" | "even") {
                return Err(th.arg_error(format!("invalid rounding mode: {}", n)));
            }
            Some(n)
        }
    };
    if mode == 'r' && x.is_finite() {
        let hm = half.as_deref().unwrap_or("up");
        if x == 0.0 {
            return Ok(if nd > 0 { s } else { Value::fixnum(0) });
        }
        if nd > 0 {
            let be = frexp_exp(x);
            if float_round_overflow(nd, be) {
                return Ok(s);
            }
            if x > 0.0 && float_round_underflow(nd, be) {
                return Ok(float_new(0.0));
            }
            if nd > 14 {
                return Ok(float_new(round_by_rational(x, nd, 'r', hm)));
            }
            let f = 10f64.powi(nd as i32);
            return Ok(float_new(round_half(x, f, hm) / f));
        }
        if nd == 0 {
            return float_to_int_checked(th, round_half(x, 1.0, hm));
        }
        let i = float_to_int_checked(th, x.trunc())?;
        return match kw {
            Some(h) => call_kw(th, i, intern("round"), &[a[0], h], Value::NIL, true),
            None => call(th, i, intern("round"), &[a[0]]),
        };
    }
    if nd > 0 {
        if !x.is_finite() || nd >= 17 {
            return Ok(s);
        }
        let p = 10f64.powi(nd as i32);
        let r = match mode {
            'f' => (x * p).floor() / p,
            'c' => (x * p).ceil() / p,
            't' => (x * p).trunc() / p,
            _ => {
                let st = format!("{:.*}", nd as usize, x);
                let parsed: f64 = st.parse().unwrap_or(x);
                // format! rounds half-even on the exact binary value: matches CRuby for non-ties
                if half.as_deref() == Some("even") { parsed } else { let y = round_half_up(x, p) / p; if (y - parsed).abs() > 0.0 && ((x * p).fract().abs() - 0.5).abs() > 1e-9 { parsed } else { y } }
            }
        };
        return Ok(float_new(r));
    }
    if !x.is_finite() {
        return Err(th.raise(vm().c.float_domain_error, float_to_s(x)));
    }
    let p = 10f64.powi((-nd) as i32);
    let y = x / p;
    let r = match mode {
        'f' => y.floor(),
        'c' => y.ceil(),
        't' => y.trunc(),
        _ => match half.as_deref() {
            Some("even") => {
                let r = y.round();
                if (y - y.trunc()).abs() == 0.5 { 2.0 * (y / 2.0).round() } else { r }
            }
            Some("down") => {
                if (y - y.trunc()).abs() == 0.5 { y.trunc() } else { y.round() }
            }
            _ => y.round(),
        },
    };
    let i = float_to_int_checked(th, r)?;
    if nd < 0 {
        return int_binop(th, IntOp::Mul, i, int_from_big(Pow::pow(BigInt::from(10), (-nd) as u32)));
    }
    Ok(i)
}
fn f_to_s(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let st = str_from(float_to_s(float_val(s)));
    set_kbits(st, ENC_ASCII);
    Ok(st)
}
fn f_hash(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let f = float_val(s);
    Ok(Value::fixnum((jdruby_runtime::fx::mix(if f == 0.0 { 0 } else { f.to_bits() }) >> 2) as i64))
}
fn f_eql(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(bool_v(is_float(a[0]) && float_val(a[0]) == float_val(s)))
}

// ---- Comparable ------------------------------------------------------------------------
fn cmp_val(th: &mut Thread, s: Value, o: Value) -> R<i64> {
    let v = call(th, s, sym::CMP, &[o])?;
    cmp_to_i(th, v, s, o)
}
fn c_eq(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if s == a[0] {
        return Ok(Value::TRUE);
    }
    let o = a[0];
    crate::array::exec_recursive(s, o, 5, Value::FALSE, || {
        let v = call(th, s, sym::CMP, &[o])?;
        if v.is_nil() {
            return Ok(Value::FALSE);
        }
        Ok(bool_v(cmp_to_i(th, v, s, o)? == 0))
    })
}
fn c_clamp(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let (lo, hi) = if a.len() == 1 {
        if !is_range(a[0]) {
            return Err(th.type_error(format!("wrong argument type {} (expected Range)", class_name(obj_class(a[0])))));
        }
        let r = rrange(a[0]);
        if r.excl && !r.end.is_nil() {
            return Err(th.arg_error("cannot clamp with an exclusive range"));
        }
        (r.beg, r.end)
    } else {
        (a[0], a[1])
    };
    if !lo.is_nil() && !hi.is_nil() && cmp_val(th, lo, hi)? > 0 {
        return Err(th.arg_error("min argument must be less than or equal to max argument"));
    }
    if !lo.is_nil() && cmp_val(th, s, lo)? < 0 {
        return Ok(lo);
    }
    if !hi.is_nil() && cmp_val(th, s, hi)? > 0 {
        return Ok(hi);
    }
    Ok(s)
}

trait MathErr {
    fn math_domain_error(&self) -> Value;
}
impl MathErr for Classes {
    fn math_domain_error(&self) -> Value {
        const_get_own(self.math, intern("DomainError")).unwrap_or(self.argument_error)
    }
}

fn num_modulo(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    // x - y * x.div(y)
    let d = call_str(th, s, "div", &[a[0]])?;
    let p = call(th, a[0], sym::MUL, &[d])?;
    call(th, s, sym::MINUS, &[p])
}
extern "C" {
    fn tgamma(x: f64) -> f64;
    fn lgamma_r(x: f64, sign: *mut i32) -> f64;
    fn erf(x: f64) -> f64;
    fn erfc(x: f64) -> f64;
    fn ldexp(x: f64, e: i32) -> f64;
    fn frexp(x: f64, e: *mut i32) -> f64;
}
/// math.c Get_Double / rb_to_float: Numeric -> Float, TypeError otherwise.
fn math_f(th: &mut Thread, v: Value) -> R<f64> {
    if is_float(v) {
        return Ok(float_val(v));
    }
    if v.is_fixnum() {
        return Ok(v.as_fixnum() as f64);
    }
    let name = if v.is_nil() { "nil".to_string() } else if v == Value::TRUE { "true".into() } else if v == Value::FALSE { "false".into() } else { class_name(obj_class(v)) };
    if !is_a(v, vm().c.numeric) {
        return Err(th.type_error(format!("can't convert {} into Float", name)));
    }
    let f = call(th, v, intern("to_f"), &[])?;
    if !is_float(f) {
        return Err(th.type_error(format!("can't convert {} into Float", name)));
    }
    Ok(float_val(f))
}
fn math_domain(th: &mut Thread, name: &str) -> Exc {
    let c = const_get_own(vm().c.math, intern("DomainError")).unwrap_or(vm().c.argument_error);
    th.raise(c, format!("Numerical argument is out of domain - {}", name))
}
/// Math functions CRuby has beyond misc.rs's set (math.c).
fn init_math() {
    let m = vm().c.math;
    def_mf(m, "gamma", 1, |th, _, a, _| {
        const FACT: [f64; 23] = {
            let mut t = [1.0f64; 23];
            let mut i = 1;
            while i < 23 {
                t[i] = t[i - 1] * i as f64;
                i += 1;
            }
            t
        };
        let d = math_f(th, a[0])?;
        if d.is_infinite() && d < 0.0 {
            return Err(math_domain(th, "gamma"));
        }
        if d == d.floor() {
            if d < 0.0 {
                return Err(math_domain(th, "gamma"));
            }
            if d == 0.0 {
                return Ok(float_new(if d.is_sign_negative() { f64::NEG_INFINITY } else { f64::INFINITY }));
            }
            if d <= 23.0 {
                return Ok(float_new(FACT[d as usize - 1]));
            }
        }
        Ok(float_new(unsafe { tgamma(d) }))
    });
    def_mf(m, "lgamma", 1, |th, _, a, _| {
        let d = math_f(th, a[0])?;
        if d.is_infinite() {
            if d < 0.0 {
                return Err(math_domain(th, "lgamma"));
            }
            return Ok(ary_new(vec![float_new(f64::INFINITY), Value::fixnum(1)]));
        }
        if d == 0.0 {
            let s = if d.is_sign_negative() { -1 } else { 1 };
            return Ok(ary_new(vec![float_new(f64::INFINITY), Value::fixnum(s)]));
        }
        let mut sign = 1i32;
        let v = unsafe { lgamma_r(d, &mut sign) };
        Ok(ary_new(vec![float_new(v), Value::fixnum(if sign < 0 { -1 } else { 1 })]))
    });
    def_mf(m, "ldexp", 2, |th, _, a, _| {
        let x = math_f(th, a[0])?;
        let e = expect_int(th, a[1])?;
        if e > i32::MAX as i64 || e < i32::MIN as i64 {
            return Err(th.range_error(format!("integer {} too {} to convert to 'int'", e, if e > 0 { "big" } else { "small" })));
        }
        Ok(float_new(unsafe { ldexp(x, e as i32) }))
    });
    def_mf(m, "frexp", 1, |th, _, a, _| {
        let x = math_f(th, a[0])?;
        let mut e = 0i32;
        let f = unsafe { frexp(x, &mut e) };
        Ok(ary_new(vec![float_new(f), Value::fixnum(e as i64)]))
    });
    def_mf(m, "erf", 1, |th, _, a, _| { let x = math_f(th, a[0])?; Ok(float_new(unsafe { erf(x) })) });
    def_mf(m, "erfc", 1, |th, _, a, _| { let x = math_f(th, a[0])?; Ok(float_new(unsafe { erfc(x) })) });
    def_mf(m, "expm1", 1, |th, _, a, _| { let x = math_f(th, a[0])?; Ok(float_new(x.exp_m1())) });
    def_mf(m, "log1p", 1, |th, _, a, _| {
        let x = math_f(th, a[0])?;
        if x < -1.0 {
            return Err(math_domain(th, "log1p"));
        }
        if x == -1.0 {
            return Ok(float_new(f64::NEG_INFINITY));
        }
        Ok(float_new(x.ln_1p()))
    });
}
pub fn init() {
    init_math();
    let c = &vm().c;
    let (num, int, flt, cmp) = (c.numeric, c.integer, c.float, c.comparable);
    include_module_boot(num, cmp);
    // Comparable
    def(cmp, "==", 1, c_eq);
    def(cmp, ">", 1, |th, s, a, _| Ok(bool_v(cmp_val(th, s, a[0])? > 0)));
    def(cmp, ">=", 1, |th, s, a, _| Ok(bool_v(cmp_val(th, s, a[0])? >= 0)));
    def(cmp, "<", 1, |th, s, a, _| Ok(bool_v(cmp_val(th, s, a[0])? < 0)));
    def(cmp, "<=", 1, |th, s, a, _| Ok(bool_v(cmp_val(th, s, a[0])? <= 0)));
    def(cmp, "between?", 2, |th, s, a, _| Ok(bool_v(cmp_val(th, s, a[0])? >= 0 && cmp_val(th, s, a[1])? <= 0)));
    def(cmp, "clamp", -1, c_clamp);
    // Numeric
    def(num, "integer?", 0, |_, s, _, _| Ok(bool_v(is_integer(s))));
    def(num, "zero?", 0, |th, s, _, _| {
        if is_integer(s) || is_float(s) || typed::<Rat>(s).is_some() {
            return Ok(bool_v(num_eq(th, s, Value::fixnum(0))?));
        }
        Ok(bool_v(call(th, s, sym::EQ, &[Value::fixnum(0)])?.truthy()))
    });
    def(num, "nonzero?", 0, |th, s, _, _| Ok(if call_str(th, s, "zero?", &[])?.truthy() { Value::NIL } else { s }));
    def(num, "dup", 0, |_, s, _, _| Ok(s));
    def(num, "clone", -1, |th, s, a, _| {
        let (_, kw) = kwargs(th, a);
        if let Some(h) = kw {
            if let Some(f) = hash_get(th, h, intern("freeze"))? {
                if f == Value::FALSE {
                    return Err(th.arg_error(format!("can't unfreeze {}", class_name(obj_class(s)))));
                }
                if !(f.is_nil() || f == Value::TRUE) {
                    return Err(th.arg_error(format!("unexpected value for freeze: {}", class_name(obj_class(f)))));
                }
            }
        }
        Ok(s)
    });
    def(num, "positive?", 0, |th, s, _, _| call(th, s, sym::GT, &[Value::fixnum(0)]));
    def(num, "negative?", 0, |th, s, _, _| call(th, s, sym::LT, &[Value::fixnum(0)]));
    def(num, "step", -1, n_step);
    def(num, "+@", 0, |_, s, _, _| Ok(s));
    def(num, "-@", 0, |th, s, _, _| call(th, Value::fixnum(0), sym::MINUS, &[s]));
    def(num, "abs", 0, |th, s, _, _| if call(th, s, sym::LT, &[Value::fixnum(0)])?.truthy() { call(th, s, sym::UMINUS, &[]) } else { Ok(s) });
    def(num, "real?", 0, |_, _, _, _| Ok(Value::TRUE));
    def(num, "finite?", 0, |_, _, _, _| Ok(Value::TRUE));
    def(num, "infinite?", 0, |_, _, _, _| Ok(Value::NIL));
    def(num, "to_int", 0, |th, s, _, _| call(th, s, sym::TO_I, &[]));
    def(num, "coerce", 1, |th, s, a, _| {
        if obj_class(s) == obj_class(a[0]) {
            return Ok(ary_new(vec![a[0], s]));
        }
        let k = vm().c.kernel;
        let x = call_str(th, k, "Float", &[a[0]])?;
        let y = call_str(th, k, "Float", &[s])?;
        Ok(ary_new(vec![x, y]))
    });
    def(num, "eql?", 1, |th, s, a, _| {
        if obj_class(s) != obj_class(a[0]) {
            return Ok(Value::FALSE);
        }
        if is_integer(s) || is_float(s) || typed::<Rat>(s).is_some() {
            return Ok(bool_v(num_eq(th, s, a[0])?));
        }
        Ok(bool_v(call(th, s, sym::EQ, &[a[0]])?.truthy()))
    });
    // Generic Numeric methods (CRuby numeric.c), expressed through the subclass's own
    // operators so user-defined Numeric subclasses work.
    def(num, "ceil", -1, |th, s, a, _| { let f = float_new(expect_f64(th, s)?); call_str(th, f, "ceil", a) });
    def(num, "floor", -1, |th, s, a, _| { let f = float_new(expect_f64(th, s)?); call_str(th, f, "floor", a) });
    def(num, "round", -1, |th, s, a, _| { let f = float_new(expect_f64(th, s)?); call_str(th, f, "round", a) });
    def(num, "truncate", -1, |th, s, a, _| { let f = float_new(expect_f64(th, s)?); call_str(th, f, "truncate", a) });
    def(num, "div", 1, |th, s, a, _| {
        if call(th, a[0], sym::EQ, &[Value::fixnum(0)])?.truthy() {
            return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
        }
        let q = call(th, s, sym::DIV, &[a[0]])?;
        call_str(th, q, "floor", &[])
    });
    def(num, "%", 1, num_modulo);
    def_alias(num, "modulo", "%");
    def(num, "divmod", 1, |th, s, a, _| {
        let d = call_str(th, s, "div", &[a[0]])?;
        let m = num_modulo(th, s, a, Value::NIL)?;
        Ok(ary_new(vec![d, m]))
    });
    def(num, "remainder", 1, |th, s, a, _| {
        // CRuby num_remainder: coerce a non-Numeric, then `%`, then the sign tests
        // (short-circuit, dynamic < / >) only when the result is not == 0
        let (mut s, mut y) = (s, a[0]);
        if !is_a(y, vm().c.numeric) {
            let pr = call_str(th, y, "coerce", &[s])?;
            if !is_array(pr) || ary_ref(pr).len() != 2 {
                return Err(th.type_error("coerce must return [x, y]"));
            }
            s = ary_ref(pr)[0];
            y = ary_ref(pr)[1];
        }
        let z = call_str(th, s, "%", &[y])?;
        let zero = Value::fixnum(0);
        if !call_str(th, z, "==", &[zero])?.truthy() {
            let flip = (call(th, s, sym::LT, &[zero])?.truthy() && call(th, y, sym::GT, &[zero])?.truthy())
                || (call(th, s, sym::GT, &[zero])?.truthy() && call(th, y, sym::LT, &[zero])?.truthy());
            if flip {
                if is_float(y) && !float_val(y).is_finite() {
                    return Ok(s);
                }
                return call(th, z, sym::MINUS, &[y]);
            }
        }
        Ok(z)
    });
    def(num, "fdiv", 1, |th, s, a, _| {
        let f = float_new(expect_f64(th, s)?);
        call(th, f, sym::DIV, &[a[0]])
    });
    // compat12: num_sadded (numerics take no singleton methods)
    def(num, "singleton_method_added", 1, |th, s, a, _| {
        let n = if is_symbol(a[0]) { sym_str(a[0]).to_string() } else { String::new() };
        // rb_remove_method_id(rb_singleton_class(x), mid): immediates raise there
        let sc = singleton_class(th, s)?;
        if is_symbol(a[0]) && cdata(sc).mtable.remove(&a[0].0).is_some() {
            vm().method_serial += 1;
            jdruby_runtime::assume::method_changed(a[0]);
        }
        Err(th.type_error(format!("can't define singleton method \"{}\" for {}", n, class_name(obj_class(s)))))
    });
    def(num, "quo", 1, |th, s, a, _| {
        if is_float(a[0]) {
            return call_str(th, s, "fdiv", &[a[0]]);
        }
        let r = call_str(th, s, "to_r", &[])?;
        if typed::<Rat>(r).is_none() {
            return Err(th.type_error(format!("can't convert {} to Rational ({}#to_r gives {})", class_name(obj_class(s)), class_name(obj_class(s)), class_name(obj_class(r)))));
        }
        call(th, r, sym::DIV, &[a[0]])
    });
    def(num, "numerator", 0, |th, s, _, _| { let r = call_str(th, s, "to_r", &[])?; call_str(th, r, "numerator", &[]) });
    def(num, "denominator", 0, |th, s, _, _| { let r = call_str(th, s, "to_r", &[])?; call_str(th, r, "denominator", &[]) });
    def_alias(num, "magnitude", "abs");
    // Integer
    undef_method(singleton_class_of(int).unwrap(), sym::NEW);
    undef_method(singleton_class_of(flt).unwrap(), sym::NEW);
    def(int, "+", 1, i_add);
    def(int, "-", 1, i_sub);
    def(int, "*", 1, i_mul);
    def(int, "/", 1, i_div);
    def(int, "div", 1, |th, s, a, _| {
        if is_float(a[0]) {
            let y = float_val(a[0]);
            if y == 0.0 {
                return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
            }
            return float_to_int_checked(th, (int_to_f64(s) / y).floor());
        }
        if typed::<Rat>(a[0]).is_some() {
            let q = call(th, s, sym::DIV, &[a[0]])?;
            return call_str(th, q, "floor", &[]);
        }
        if !is_integer(a[0]) && a[0].is_heap() {
            return coerce_bin(th, s, a[0], intern("div"));
        }
        int_arith(th, s, a[0], IntOp::Div, sym::DIV)
    });
    def(int, "%", 1, i_mod);
    def_alias(int, "modulo", "%");
    def(int, "**", 1, i_pow);
    def(int, "pow", -1, i_pow_mod);
    def(int, "-@", 0, |th, s, _, _| int_binop(th, IntOp::Sub, Value::fixnum(0), s));
    def(int, "~", 0, |_, s, _, _| Ok(if s.is_fixnum() { Value::fixnum(!s.as_fixnum()) } else { int_from_big(!big_of(s)) }));
    def(int, "&", 1, |th, s, a, _| bitop(th, s, a[0], '&'));
    def(int, "|", 1, |th, s, a, _| bitop(th, s, a[0], '|'));
    def(int, "^", 1, |th, s, a, _| bitop(th, s, a[0], '^'));
    def(int, "<<", 1, |th, s, a, _| shift(th, s, a[0], true));
    def(int, ">>", 1, |th, s, a, _| shift(th, s, a[0], false));
    def(int, "[]", -1, i_aref);
    def(int, "<=>", 1, i_cmp);
    def(int, "==", 1, n_eq);
    def(int, "===", 1, n_eq);
    def(int, "<", 1, |th, s, a, _| i_cmp_op(th, s, a[0], sym::LT, |o| o.is_lt()));
    def(int, "<=", 1, |th, s, a, _| i_cmp_op(th, s, a[0], sym::LE, |o| o.is_le()));
    def(int, ">", 1, |th, s, a, _| i_cmp_op(th, s, a[0], sym::GT, |o| o.is_gt()));
    def(int, ">=", 1, |th, s, a, _| i_cmp_op(th, s, a[0], sym::GE, |o| o.is_ge()));
    def(int, "abs", 0, |_, s, _, _| Ok(big_abs(s)));
    def_alias(int, "magnitude", "abs");
    def(int, "to_s", -1, i_to_s);
    def(int, "inspect", -1, i_to_s);
    def(int, "to_i", 0, |_, s, _, _| Ok(s));
    def(int, "to_int", 0, |_, s, _, _| Ok(s));
    def(int, "to_f", 0, |_, s, _, _| Ok(float_new(int_to_f64(s))));
    def(int, "to_r", 0, |_, s, _, _| Ok(rat_make(big_of(s), BigInt::one())));
    def(int, "numerator", 0, |_, s, _, _| Ok(s));
    def(int, "denominator", 0, |_, _, _, _| Ok(Value::fixnum(1)));
    def(int, "rationalize", -1, |th, s, a, _| { check_args(th, a, 0, 1)?; Ok(rat_make(big_of(s), BigInt::one())) });
    def(int, "chr", -1, i_chr);
    def(int, "ord", 0, |_, s, _, _| Ok(s));
    def(int, "times", 0, i_times);
    def(int, "upto", 1, i_upto);
    def(int, "downto", 1, i_downto);
    def(int, "succ", 0, |th, s, _, _| int_binop(th, IntOp::Add, s, Value::fixnum(1)));
    def_alias(int, "next", "succ");
    def(int, "pred", 0, |th, s, _, _| int_binop(th, IntOp::Sub, s, Value::fixnum(1)));
    def(int, "even?", 0, |_, s, _, _| Ok(bool_v(if s.is_fixnum() { s.as_fixnum() & 1 == 0 } else { big_of(s).is_even() })));
    def(int, "odd?", 0, |_, s, _, _| Ok(bool_v(if s.is_fixnum() { s.as_fixnum() & 1 == 1 } else { big_of(s).is_odd() })));
    def(int, "zero?", 0, |_, s, _, _| Ok(bool_v(int_is_zero(s))));
    def(int, "positive?", 0, |_, s, _, _| Ok(bool_v(!int_is_neg(s) && !int_is_zero(s))));
    def(int, "negative?", 0, |_, s, _, _| Ok(bool_v(int_is_neg(s))));
    def(int, "divmod", 1, i_divmod);
    def(int, "remainder", 1, i_remainder);
    def(int, "fdiv", 1, i_fdiv);
    def(int, "quo", 1, |th, s, a, _| { if is_float(a[0]) { return Ok(float_new(int_to_f64(s) / float_val(a[0]))); } let r = rat_make(big_of(s), BigInt::one()); rat_binop(th, r, a[0], '/') });
    def(int, "ceildiv", 1, i_ceildiv);
    def(int, "gcd", 1, i_gcd);
    def(int, "lcm", 1, i_lcm);
    def(int, "gcdlcm", 1, |th, s, a, b| { let g = i_gcd(th, s, a, b)?; let l = i_lcm(th, s, a, b)?; Ok(ary_new(vec![g, l])) });
    def(int, "digits", -1, i_digits);
    def(int, "bit_length", 0, i_bit_length);
    def(int, "size", 0, |_, s, _, _| Ok(Value::fixnum(if s.is_fixnum() { 8 } else { ((big_of(s).bits() + 7) / 8) as i64 })));
    def(int, "floor", -1, |th, s, a, _| int_round_digits(th, s, a, 'f'));
    def(int, "ceil", -1, |th, s, a, _| int_round_digits(th, s, a, 'c'));
    def(int, "round", -1, |th, s, a, _| int_round_digits(th, s, a, 'r'));
    def(int, "truncate", -1, |th, s, a, _| int_round_digits(th, s, a, 't'));
    def(int, "integer?", 0, |_, _, _, _| Ok(Value::TRUE));
    def(int, "hash", 0, |_, s, _, _| Ok(Value::fixnum((jdruby_runtime::fx::mix(if s.is_fixnum() { s.0 } else { jdruby_runtime::fx::hash_bytes(&big_of(s).to_signed_bytes_le()) }) >> 2) as i64)));
    def(int, "eql?", 1, |_, s, a, _| Ok(bool_v(is_integer(a[0]) && int_cmp(s, a[0]).is_eq())));
    def(int, "coerce", 1, i_coerce);
    def(int, "allbits?", 1, |th, s, a, _| { let m = expect_integer(th, a[0])?; let r = bitop(th, s, m, '&')?; Ok(bool_v(int_cmp(r, m).is_eq())) });
    def(int, "anybits?", 1, |th, s, a, _| { let m = expect_integer(th, a[0])?; let r = bitop(th, s, m, '&')?; Ok(bool_v(!int_is_zero(r))) });
    def(int, "nobits?", 1, |th, s, a, _| { let m = expect_integer(th, a[0])?; let r = bitop(th, s, m, '&')?; Ok(bool_v(int_is_zero(r))) });
    def_s(int, "sqrt", 1, i_sqrt);
    def_s(int, "try_convert", 1, |th, _, a, _| {
        if is_integer(a[0]) {
            return Ok(a[0]);
        }
        match call_opt(th, a[0], intern("to_int"), &[])? {
            None => Ok(Value::NIL),
            Some(v) if is_integer(v) || v.is_nil() => Ok(v),
            Some(v) => Err(th.type_error(format!("can't convert {} to Integer ({}#to_int gives {})", class_name(obj_class(a[0])), class_name(obj_class(a[0])), class_name(obj_class(v))))),
        }
    });
    // Float
    def(flt, "+", 1, |th, s, a, _| f_arith(th, s, a[0], IntOp::Add, sym::PLUS));
    def(flt, "-", 1, |th, s, a, _| f_arith(th, s, a[0], IntOp::Sub, sym::MINUS));
    def(flt, "*", 1, |th, s, a, _| f_arith(th, s, a[0], IntOp::Mul, sym::MUL));
    def(flt, "/", 1, |th, s, a, _| f_arith(th, s, a[0], IntOp::Div, sym::DIV));
    def(flt, "fdiv", 1, |th, s, a, _| f_arith(th, s, a[0], IntOp::Div, sym::DIV));
    def_alias(flt, "quo", "fdiv"); // compat11: Float#quo is an alias of fdiv
    def(flt, "%", 1, |th, s, a, _| f_arith(th, s, a[0], IntOp::Mod, sym::MOD));
    def_alias(flt, "modulo", "%");
    def(flt, "**", 1, |th, s, a, _| {
        let y = expect_f64(th, a[0])?;
        let x = float_val(s);
        // compat12 (flo_pow): a negative base to a non-integer power is Complex
        // (rb_dbl_complex_new_polar_pi(pow(-x, y), y))
        if x < 0.0 && y.is_finite() && y.fract() != 0.0 {
            let cc = const_get_own(vm().c.object, intern("Complex")).unwrap_or(Value::NIL);
            if cc.truthy() {
                let r = (-x).powf(y);
                let t = std::f64::consts::PI * y;
                return call_str(th, cc, "polar", &[float_new(r), float_new(t)]);
            }
        }
        Ok(float_new(x.powf(y)))
    });
    def(flt, "pow", 1, |th, s, a, _| { let y = expect_f64(th, a[0])?; Ok(float_new(float_val(s).powf(y))) });
    def(flt, "-@", 0, |_, s, _, _| Ok(float_new(-float_val(s))));
    def(flt, "divmod", 1, f_divmod);
    // flo_numerator / flo_denominator: NaN and infinities answer themselves / 1
    def(flt, "numerator", 0, |th, s, _, _| { let f = float_val(s); if !f.is_finite() { return Ok(s); } let r = call_str(th, s, "to_r", &[])?; call_str(th, r, "numerator", &[]) });
    def(flt, "denominator", 0, |th, s, _, _| { let f = float_val(s); if !f.is_finite() { return Ok(Value::fixnum(1)); } let r = call_str(th, s, "to_r", &[])?; call_str(th, r, "denominator", &[]) });
    def(flt, "div", 1, |th, s, a, _| { let y = expect_f64(th, a[0])?; if y == 0.0 { return Err(th.raise(vm().c.zero_division_error, "divided by 0")); } float_to_int_checked(th, (float_val(s) / y).floor()) });
    def(flt, "<=>", 1, f_cmp);
    def(flt, "==", 1, n_eq);
    def(flt, "===", 1, n_eq);
    def(flt, "<", 1, |th, s, a, _| f_cmp_op(th, s, a[0], sym::LT, |o| o.is_lt()));
    def(flt, "<=", 1, |th, s, a, _| f_cmp_op(th, s, a[0], sym::LE, |o| o.is_le()));
    def(flt, ">", 1, |th, s, a, _| f_cmp_op(th, s, a[0], sym::GT, |o| o.is_gt()));
    def(flt, ">=", 1, |th, s, a, _| f_cmp_op(th, s, a[0], sym::GE, |o| o.is_ge()));
    def(flt, "abs", 0, |_, s, _, _| Ok(float_new(float_val(s).abs())));
    def(flt, "magnitude", 0, |_, s, _, _| Ok(float_new(float_val(s).abs())));
    def(flt, "to_s", 0, f_to_s);
    def(flt, "inspect", 0, f_to_s);
    def(flt, "to_f", 0, |_, s, _, _| Ok(s));
    def(flt, "to_i", 0, |th, s, _, _| float_to_int_checked(th, float_val(s)));
    def_alias(flt, "to_int", "to_i");
    def(flt, "to_r", 0, |th, s, _, _| {
        let f = float_val(s);
        if !f.is_finite() {
            return Err(th.raise(vm().c.float_domain_error, float_to_s(f)));
        }
        let bits = f.to_bits();
        let exp = ((bits >> 52) & 0x7ff) as i64;
        let mant = if exp == 0 { (bits & ((1 << 52) - 1)) << 1 } else { (bits & ((1 << 52) - 1)) | (1 << 52) };
        let e = exp - 1075;
        let m = BigInt::from(mant) * if f < 0.0 { -1 } else { 1 };
        Ok(if e >= 0 { rat_make(m << e as usize, BigInt::one()) } else { rat_make(m, BigInt::one() << (-e) as usize) })
    });
    def(flt, "rationalize", -1, f_rationalize);
    def(c.rational, "rationalize", -1, r_rationalize);
    def(flt, "remainder", 1, |th, s, a, _| { let x = float_val(s); let y = expect_f64(th, a[0])?; if y == 0.0 { return Err(th.raise(vm().c.zero_division_error, "divided by 0")); } Ok(float_new(x % y)) });
    def(flt, "floor", -1, |th, s, a, _| f_round_common(th, s, a, 'f'));
    def(flt, "ceil", -1, |th, s, a, _| f_round_common(th, s, a, 'c'));
    def(flt, "round", -1, |th, s, a, _| f_round_common(th, s, a, 'r'));
    def(flt, "truncate", -1, |th, s, a, _| f_round_common(th, s, a, 't'));
    def(flt, "nan?", 0, |_, s, _, _| Ok(bool_v(float_val(s).is_nan())));
    def(flt, "finite?", 0, |_, s, _, _| Ok(bool_v(float_val(s).is_finite())));
    def(flt, "infinite?", 0, |_, s, _, _| { let f = float_val(s); Ok(if f.is_infinite() { Value::fixnum(if f > 0.0 { 1 } else { -1 }) } else { Value::NIL }) });
    def(flt, "zero?", 0, |_, s, _, _| Ok(bool_v(float_val(s) == 0.0)));
    def(flt, "positive?", 0, |_, s, _, _| Ok(bool_v(float_val(s) > 0.0)));
    def(flt, "negative?", 0, |_, s, _, _| Ok(bool_v(float_val(s) < 0.0)));
    def(flt, "hash", 0, f_hash);
    def(flt, "eql?", 1, f_eql);
    // num_coerce: other non-Numeric values go through Kernel#Float ("2.5" -> 2.5)
    def(flt, "coerce", 1, |th, s, a, _| {
        let y = if is_string(a[0]) { call_str(th, vm().c.kernel, "Float", &[a[0]])? } else { float_new(expect_f64(th, a[0])?) };
        Ok(ary_new(vec![y, s]))
    });
    def(flt, "next_float", 0, |_, s, _, _| { let f = float_val(s); Ok(float_new(if f.is_nan() || f == f64::INFINITY { f } else if f == 0.0 { f64::from_bits(1) } else if f > 0.0 { f64::from_bits(f.to_bits() + 1) } else { f64::from_bits(f.to_bits() - 1) })) });
    def(flt, "prev_float", 0, |_, s, _, _| { let f = float_val(s); Ok(float_new(if f.is_nan() || f == f64::NEG_INFINITY { f } else if f == 0.0 { -f64::from_bits(1) } else if f > 0.0 { f64::from_bits(f.to_bits() - 1) } else { f64::from_bits(f.to_bits() + 1) })) });
    for (n, v) in [("INFINITY", f64::INFINITY), ("NAN", f64::NAN), ("EPSILON", f64::EPSILON), ("MAX", f64::MAX), ("MIN", f64::MIN_POSITIVE)] {
        const_set(flt, intern(n), float_new(v));
    }
    const_set(flt, intern("DIG"), Value::fixnum(15));
    for (n, v) in [("MAX_10_EXP", 308), ("MIN_10_EXP", -307), ("MAX_EXP", 1024), ("MIN_EXP", -1021), ("RADIX", 2)] {
        if const_get_own(flt, intern(n)).is_none() {
            const_set(flt, intern(n), Value::fixnum(v));
        }
    }
    const_set(flt, intern("MANT_DIG"), Value::fixnum(53));
    const_set(flt, intern("RADIX"), Value::fixnum(2));
    // Rational
    let rat = c.rational;
    undef_method(singleton_class_of(rat).unwrap(), sym::NEW);
    def(rat, "numerator", 0, |_, s, _, _| Ok(int_from_big(typed::<Rat>(s).unwrap().num())));
    def(rat, "denominator", 0, |_, s, _, _| Ok(int_from_big(typed::<Rat>(s).unwrap().den())));
    def_private(rat, "marshal_dump", 0, |_, s, _, _| {
        let r = typed::<Rat>(s).unwrap();
        Ok(ary_new(vec![r.n, r.d]))
    });
    def(rat, "+", 1, |th, s, a, _| rat_binop(th, s, a[0], '+'));
    def(rat, "-", 1, |th, s, a, _| rat_binop(th, s, a[0], '-'));
    def(rat, "*", 1, |th, s, a, _| rat_binop(th, s, a[0], '*'));
    def(rat, "/", 1, |th, s, a, _| rat_binop(th, s, a[0], '/'));
    alias_method(main_thread(), rat, intern("quo"), intern("/")).ok();
    // rational.c nurat_expt
    def(rat, "**", 1, |th, s, a, _| {
        let r = typed::<Rat>(s).unwrap();
        let mut o = a[0];
        // an integral Rational exponent counts as an Integer
        if let Some(x) = typed::<Rat>(o) {
            if x.den().is_one() {
                o = int_from_big(x.num());
            }
        }
        if is_integer(o) && !o.is_fixnum() {
            if r.den().is_one() && (r.num().is_one() || (-r.num()).is_one()) {
                let odd = big_of(o).is_odd();
                return Ok(rat_make(if r.num().is_negative() && odd { -BigInt::one() } else { BigInt::one() }, BigInt::one()));
            }
            if r.num().is_zero() {
                if big_of(o).is_negative() {
                    return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
                }
                return Ok(rat_make(BigInt::zero(), BigInt::one()));
            }
            return Err(th.arg_error("exponent is too large"));
        }
        if !o.is_fixnum() {
            let neg = if is_float(o) {
                None
            } else if let Some(x) = typed::<Rat>(o) {
                Some(x.num().is_negative())
            } else {
                return coerce_bin(th, s, o, intern("**"));
            };
            if r.num().is_zero() && neg == Some(true) {
                return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
            }
            // a negative base with a non-integral exponent gives a Complex (rb_float_pow)
            if r.num().is_negative() && !(is_float(o) && float_val(o).fract() == 0.0) {
                let c = crate::complex::cpx_new(float_new(rat_to_f(s)), Value::fixnum(0));
                return call(th, c, intern("**"), &[o]);
            }
            return call(th, float_new(rat_to_f(s)), intern("**"), &[o]);
        }
        {
            let e = o.as_fixnum();
            let (n, d) = (Pow::pow(r.num(), e.unsigned_abs() as u32), Pow::pow(r.den(), e.unsigned_abs() as u32));
            if e < 0 {
                if n.is_zero() {
                    return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
                }
                return Ok(rat_make(d, n));
            }
            Ok(rat_make(n, d))
        }
    });
    def(rat, "-@", 0, |_, s, _, _| { let r = typed::<Rat>(s).unwrap(); Ok(rat_make(-r.num(), r.den())) });
    def(rat, "==", 1, |th, s, a, _| {
        let other = a[0];
        if is_integer(other) || is_float(other) || typed::<Rat>(other).is_some() {
            return Ok(bool_v(rat_cmp(s, other).is_some_and(|ord| ord.is_eq())));
        }
        Ok(bool_v(call(th, other, sym::EQ, &[s])?.truthy()))
    });
    def(rat, "<=>", 1, |th, s, a, _| {
        let b = a[0];
        if let Some(o) = rat_cmp(s, b) {
            return Ok(Value::fixnum(o as i64));
        }
        if is_float(b) || is_integer(b) || typed::<Rat>(b).is_some() {
            return Ok(Value::NIL);
        }
        // rb_num_coerce_cmp
        if b.is_heap() && !is_string(b) {
            if let Some(pair) = call_opt(th, b, sym::COERCE, &[s])? {
                if is_array(pair) && ary(pair).len() == 2 {
                    let (x, y) = (ary(pair)[0], ary(pair)[1]);
                    return call(th, x, sym::CMP, &[y]);
                }
            }
        }
        Ok(Value::NIL)
    });
    def(rat, "to_f", 0, |_, s, _, _| Ok(float_new(rat_to_f(s))));
    def(rat, "to_i", 0, |_, s, _, _| { let r = typed::<Rat>(s).unwrap(); let q = &r.num() / &r.den(); Ok(int_from_big(q)) });
    def(rat, "truncate", -1, |th, s, a, _| rat_round(th, s, a, 't'));
    def(rat, "floor", -1, |th, s, a, _| rat_round(th, s, a, 'f'));
    def(rat, "ceil", -1, |th, s, a, _| rat_round(th, s, a, 'c'));
    def(rat, "round", -1, |th, s, a, _| rat_round(th, s, a, 'r'));
    def(rat, "to_r", 0, |_, s, _, _| Ok(s));
    def(rat, "zero?", 0, |_, s, _, _| Ok(bool_v(typed::<Rat>(s).unwrap().num().is_zero())));
    def(rat, "negative?", 0, |_, s, _, _| Ok(bool_v(typed::<Rat>(s).unwrap().num().is_negative())));
    def(rat, "positive?", 0, |_, s, _, _| Ok(bool_v(typed::<Rat>(s).unwrap().num().is_positive())));
    def(rat, "abs", 0, |_, s, _, _| { let r = typed::<Rat>(s).unwrap(); Ok(rat_make(r.num().abs(), r.den())) });
    alias_method(main_thread(), rat, intern("magnitude"), intern("abs")).ok();
    def(rat, "to_s", 0, |_, s, _, _| { let r = typed::<Rat>(s).unwrap(); Ok(str_from(format!("{}/{}", r.num(), r.den()))) });
    def(rat, "inspect", 0, |_, s, _, _| { let r = typed::<Rat>(s).unwrap(); Ok(str_from(format!("({}/{})", r.num(), r.den()))) });
    def(rat, "hash", 0, |_, s, _, _| { let r = typed::<Rat>(s).unwrap(); Ok(Value::fixnum((jdruby_runtime::fx::hash_bytes(format!("{}/{}", r.num(), r.den()).as_bytes()) >> 2) as i64)) });
    def(rat, "eql?", 1, |_, s, a, _| Ok(bool_v(typed::<Rat>(a[0]).is_some() && rat_cmp(s, a[0]).is_some_and(|o| o.is_eq()))));
    def(rat, "coerce", 1, |th, s, a, _| {
        let mut x = a[0];
        if let Some(c) = typed::<crate::complex::Cpx>(x) {
            if !is_float(c.im) && rb_eq(th, c.im, Value::fixnum(0))? {
                x = c.re;
                if is_float(x) {
                    x = to_rational(th, x)?;
                }
            } else {
                return Ok(ary_new(vec![x, crate::complex::cpx_new(s, Value::fixnum(0))]));
            }
        }
        if is_integer(x) {
            Ok(ary_new(vec![rat_make(big_of(x), BigInt::one()), s]))
        } else if typed::<Rat>(x).is_some() {
            Ok(ary_new(vec![x, s]))
        } else if is_float(x) {
            Ok(ary_new(vec![x, float_new(rat_to_f(s))]))
        } else {
            Err(th.type_error(format!("{} can't be coerced into Rational", class_name(obj_class(x)))))
        }
    });
    def_mf(c.kernel, "Rational", -1, |th, _, a, _| {
        let (a, kw) = kwargs(th, a);
        check_args(th, &a, 1, 2)?;
        let raise = crate::kernel::exception_kw(th, kw)?;
        let a2 = a.get(1).copied().unwrap_or(Value::UNDEF);
        if raise {
            return nurat_convert(th, a[0], a2, true);
        }
        match nurat_convert(th, a[0], a2, false) {
            Ok(v) => Ok(v),
            Err(_) => {
                th.clear_pending();
                Ok(Value::NIL)
            }
        }
    });
}
/// rational.c to_rational: `to_r` that must give a Rational.
fn to_rational(th: &mut Thread, v: Value) -> R {
    let cn = |v: Value| if v.is_nil() { "nil".to_string() } else if v == Value::TRUE { "true".into() } else if v == Value::FALSE { "false".into() } else { class_name(obj_class(v)) };
    if !respond_to(v, intern("to_r"), true) {
        return Err(th.type_error(format!("can't convert {} into Rational", cn(v))));
    }
    let r = call(th, v, intern("to_r"), &[])?;
    if typed::<Rat>(r).is_none() {
        return Err(th.type_error(format!("can't convert {} into Rational ({}#to_r gives {})", cn(v), cn(v), cn(r))));
    }
    Ok(r)
}
/// rational.c nurat_convert (`a2` UNDEF = one argument).
fn nurat_convert(th: &mut Thread, a1: Value, a2: Value, raise: bool) -> R {
    let (mut a1, mut a2) = (a1, a2);
    if a1.is_nil() || a2.is_nil() {
        return Err(th.type_error("can't convert nil into Rational"));
    }
    let exact_zero = |v: Value| v.is_fixnum() && v.as_fixnum() == 0;
    for x in [&mut a1, &mut a2] {
        if let Some(c) = typed::<crate::complex::Cpx>(*x) {
            if exact_zero(c.im) {
                *x = c.re;
            }
        }
    }
    let is_rat = |v: Value| typed::<Rat>(v).is_some();
    for (i, x) in [&mut a1, &mut a2].into_iter().enumerate() {
        let v = *x;
        if v.is_undef() || is_integer(v) || is_rat(v) {
        } else if is_float(v) {
            *x = call(th, v, intern("to_r"), &[])?;
        } else if is_string(v) {
            let st = str_lossy(v);
            *x = match parse_rational_str(st.trim()) {
                Some((n, d)) if !d.is_zero() => rat_make(n, d),
                Some(_) => return Err(th.raise(vm().c.zero_division_error, "divided by 0")),
                _ => return Err(th.arg_error(format!("invalid value for convert(): {}", str_inspect(v)))),
            };
        } else if !respond_to(v, intern("to_r"), true) && respond_to(v, intern("to_int"), true) {
            // rb_protect(rb_check_to_int): errors are swallowed
            match call(th, v, intern("to_int"), &[]) {
                Ok(t) if is_integer(t) => *x = t,
                Ok(_) => {}
                Err(_) => {
                    th.clear_pending();
                }
            }
        }
        let _ = i;
    }
    if is_rat(a1) && (a2.is_undef() || (a2.is_fixnum() && a2.as_fixnum() == 1)) {
        return Ok(a1);
    }
    let numeric = |v: Value| is_a(v, vm().c.numeric);
    if a2.is_undef() {
        if !is_integer(a1) {
            return to_rational(th, a1);
        }
    } else {
        if !numeric(a1) {
            a1 = to_rational(th, a1)?;
        }
        if !numeric(a2) {
            a2 = to_rational(th, a2)?;
        }
        if !is_integer(a1) || !is_integer(a2) {
            if let Ok(t) = to_rational(th, a1) {
                a1 = t;
            } else {
                th.clear_pending();
            }
            return call(th, a1, intern("/"), &[a2]);
        }
    }
    let int_value = |th: &mut Thread, v: Value| -> R {
        if is_integer(v) {
            return Ok(v);
        }
        Err(th.type_error("not an integer"))
    };
    let a1 = int_value(th, a1)?;
    let a2 = if a2.is_undef() {
        Value::fixnum(1)
    } else if !is_integer(a2) && !raise {
        return Ok(Value::NIL);
    } else {
        int_value(th, a2)?
    };
    rational_new(th, a1, a2)
}
/// "-1.25e2/3" -> exact (numerator, denominator); None when malformed (CRuby read_rat).
pub fn parse_rational_str(st: &str) -> Option<(BigInt, BigInt)> {
    fn decimal(t: &str) -> Option<(BigInt, BigInt)> {
        let t = t.replace('_', "");
        let (neg, t) = match t.as_bytes().first() {
            Some(b'-') => (true, &t[1..]),
            Some(b'+') => (false, &t[1..]),
            _ => (false, &t[..]),
        };
        let (mant, exp) = match t.find(['e', 'E']) {
            Some(i) => (&t[..i], t[i + 1..].parse::<i64>().ok()?),
            None => (t, 0),
        };
        let (ip, fp) = mant.split_once('.').unwrap_or((mant, ""));
        if (ip.is_empty() && fp.is_empty()) || !ip.bytes().all(|c| c.is_ascii_digit()) || !fp.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let digits = format!("{}{}", ip, fp);
        let mut n: BigInt = if digits.is_empty() { BigInt::zero() } else { digits.parse().ok()? };
        let mut d = BigInt::one();
        let e = exp - fp.len() as i64;
        if e >= 0 {
            n *= BigInt::from(10u32).pow(e as u32);
        } else {
            d = BigInt::from(10u32).pow((-e) as u32);
        }
        if neg {
            n = -n;
        }
        Some((n, d))
    }
    let (a, b) = match st.split_once('/') {
        Some((a, b)) => (a.trim_end(), Some(b.trim_start())),
        None => (st, None),
    };
    let (n1, d1) = decimal(a)?;
    match b {
        None => Some((n1, d1)),
        Some(b) => {
            if !b.bytes().all(|c| c.is_ascii_digit() || c == b'_') || b.is_empty() {
                return None;
            }
            let (n2, d2) = decimal(b)?;
            Some((n1 * d2, d1 * n2))
        }
    }
}
fn include_module_boot(c: Value, m: Value) {
    let th = main_thread();
    let _ = include_module(th, c, m);
}
