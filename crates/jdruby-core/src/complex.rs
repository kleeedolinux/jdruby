//! `Complex` (components are any real Numeric; arithmetic dispatches on them).
use crate::util::*;
use crate::string::enc_info;
use jdruby_runtime::*;
use jdruby_gc::Visitor;

#[derive(Clone)]
pub struct Cpx {
    pub re: Value,
    pub im: Value,
}
impl Payload for Cpx {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.re);
        v.visit_slot(&mut self.im);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Cpx { re: self.re, im: self.im }))
    }
}
impl InlinePayload for Cpx {
    const TAG: u8 = 3;
}
pub fn cpx_new(re: Value, im: Value) -> Value {
    freeze(inline_new(vm().c.complex, Kind::Complex, Cpx { re, im }))
}
pub fn is_complex(v: Value) -> bool {
    typed::<Cpx>(v).is_some()
}
fn parts(v: Value) -> (Value, Value) {
    match typed::<Cpx>(v) {
        Some(c) => (c.re, c.im),
        None => (v, Value::fixnum(0)),
    }
}
fn is_real(th: &mut Thread, v: Value) -> R<bool> {
    if is_integer(v) || is_float(v) {
        return Ok(true);
    }
    if is_complex(v) {
        return Ok(false);
    }
    Ok(is_a(v, vm().c.numeric) && call_str(th, v, "real?", &[])?.truthy())
}
fn op(th: &mut Thread, a: Value, name: &str, b: Value) -> R {
    call_str(th, a, name, &[b])
}
/// k_exact_zero_p: Integer 0 or Rational 0.
fn is_zero_exact(v: Value) -> bool {
    v == Value::fixnum(0) || typed::<crate::numeric::Rat>(v).is_some_and(|r| r.num() == num_bigint::BigInt::from(0))
}
fn real_component(th: &mut Thread, v: Value) -> R {
    if is_complex(v) {
        let (real, imag) = parts(v);
        if rb_eq(th, imag, Value::fixnum(0))? {
            return Ok(real);
        }
    } else if is_real(th, v)? {
        return Ok(v);
    }
    Err(th.type_error("not a real"))
}
fn neg_sign(th: &mut Thread, v: Value) -> R<bool> {
    if is_float(v) {
        let f = float_val(v);
        return Ok(f.is_sign_negative() && !f.is_nan());
    }
    Ok(call_str(th, v, "<", &[Value::fixnum(0)])?.truthy())
}
fn format(th: &mut Thread, s: Value, insp: bool) -> R<String> {
    let (re, im) = parts(s);
    let f = |th: &mut Thread, v: Value| -> R<String> { if insp { inspect_str(th, v) } else { Ok(str_lossy(to_s(th, v)?)) } };
    let mut out = f(th, re)?;
    let neg = neg_sign(th, im)?;
    out.push(if neg { '-' } else { '+' });
    let aim = if neg { if is_float(im) { float_new(-float_val(im)) } else { call_str(th, im, "-@", &[])? } } else { im };
    let is = f(th, aim)?;
    out.push_str(&is);
    if !is.ends_with(|c: char| c.is_ascii_digit()) {
        out.push('*');
    }
    out.push('i');
    Ok(out)
}
fn num_quo(th: &mut Thread, a: Value, b: Value) -> R {
    let q = op(th, a, if is_float(a) { "/" } else { "quo" }, b)?;
    if let Some(r) = typed::<crate::numeric::Rat>(q) {
        if r.den() == num_bigint::BigInt::from(1) {
            return Ok(int_from_big(r.num()));
        }
    }
    Ok(q)
}
fn mul(th: &mut Thread, s: Value, o: Value) -> R {
    if !is_complex(o) && !is_real(th, o)? {
        return crate::numeric::coerce_bin(th, s, o, intern("*"));
    }
    let (a, b) = parts(s);
    if !is_complex(o) {
        return Ok(cpx_new(op(th, a, "*", o)?, op(th, b, "*", o)?));
    }
    let (c, d) = parts(o);
    let ac = op(th, a, "*", c)?;
    let bd = op(th, b, "*", d)?;
    let ad = op(th, a, "*", d)?;
    let bc = op(th, b, "*", c)?;
    let re = op(th, ac, "-", bd)?;
    let im = op(th, ad, "+", bc)?;
    Ok(cpx_new(re, im))
}
fn div(th: &mut Thread, s: Value, o: Value) -> R {
    if !is_complex(o) && !is_real(th, o)? {
        let name = if is_a(o, vm().c.numeric) { "quo" } else { "/" };
        return crate::numeric::coerce_bin(th, s, o, intern(name));
    }
    let (a, b) = parts(s);
    if !is_complex(o) {
        if o == Value::fixnum(0) {
            return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
        }
        let re = num_quo(th, a, o)?;
        let im = num_quo(th, b, o)?;
        return Ok(cpx_new(re, im));
    }
    let (c, d) = parts(o);
    let cc = op(th, c, "*", c)?;
    let dd = op(th, d, "*", d)?;
    let den = op(th, cc, "+", dd)?;
    if den == Value::fixnum(0) {
        return Err(th.raise(vm().c.zero_division_error, "divided by 0"));
    }
    let ac = op(th, a, "*", c)?;
    let bd = op(th, b, "*", d)?;
    let bc = op(th, b, "*", c)?;
    let ad = op(th, a, "*", d)?;
    let rn = op(th, ac, "+", bd)?;
    let inn = op(th, bc, "-", ad)?;
    let re = num_quo(th, rn, den)?;
    let im = num_quo(th, inn, den)?;
    Ok(cpx_new(re, im))
}
fn addsub(th: &mut Thread, s: Value, o: Value, name: &str) -> R {
    let (a, b) = parts(s);
    if !is_complex(o) && !is_real(th, o)? {
        return crate::numeric::coerce_bin(th, s, o, intern(name));
    }
    let (c, d) = parts(o);
    let re = op(th, a, name, c)?;
    let im = op(th, b, name, d)?;
    Ok(cpx_new(re, im))
}
fn to_f(th: &mut Thread, v: Value) -> R<f64> {
    expect_f64(th, v)
}
fn abs_f(th: &mut Thread, s: Value) -> R<f64> {
    let (a, b) = parts(s);
    Ok(to_f(th, a)?.hypot(to_f(th, b)?))
}
fn arg_f(th: &mut Thread, s: Value) -> R<f64> {
    let (a, b) = parts(s);
    Ok(to_f(th, b)?.atan2(to_f(th, a)?))
}
fn pow(th: &mut Thread, s: Value, e: Value) -> R {
    if !is_complex(e) && !is_real(th, e)? {
        return crate::numeric::coerce_bin(th, s, e, intern("**"));
    }
    if is_integer(e) && e.is_fixnum() {
        let n = e.as_fixnum();
        let mut acc = cpx_new(Value::fixnum(1), Value::fixnum(0));
        let mut base = s;
        let mut k = n.unsigned_abs();
        while k > 0 {
            if k & 1 == 1 {
                acc = mul(th, acc, base)?;
            }
            base = mul(th, base, base)?;
            k >>= 1;
        }
        if n < 0 {
            let one = cpx_new(Value::fixnum(1), Value::fixnum(0));
            return div(th, one, acc);
        }
        return Ok(acc);
    }
    let (r, t) = (abs_f(th, s)?, arg_f(th, s)?);
    let (er, ei) = if is_complex(e) { let (x, y) = parts(e); (to_f(th, x)?, to_f(th, y)?) } else { (to_f(th, e)?, 0.0) };
    let lr = r.ln();
    let nr = (er * lr - ei * t).exp();
    let nt = ei * lr + er * t;
    Ok(cpx_new(float_new(nr * nt.cos()), float_new(nr * nt.sin())))
}
fn c_eq(th: &mut Thread, s: Value, o: Value) -> R<bool> {
    let (a, b) = parts(s);
    if is_complex(o) {
        let (c, d) = parts(o);
        return Ok(rb_eq(th, a, c)? && rb_eq(th, b, d)?);
    }
    if is_a(o, vm().c.numeric) {
        return Ok(rb_eq(th, a, o)? && rb_eq(th, b, Value::fixnum(0))?);
    }
    rb_eq(th, o, s)
}
fn to_real(th: &mut Thread, s: Value, what: &str) -> R {
    let (a, b) = parts(s);
    if (is_float(b) && what != "Rational") || !rb_eq(th, b, Value::fixnum(0))? {
        let st = format(th, s, false)?;
        return Err(th.raise(vm().c.range_error, format!("can't convert {} into {}", st, what)));
    }
    let m = match what {
        "Integer" => "to_i",
        "Float" => "to_f",
        _ => "to_r",
    };
    call_str(th, a, m, &[])
}
/// One real number at `b[*i..]` (CRuby read_num): [sign] digits [. digits] [e [sign] digits]
/// [/ digits], underscores between digits. Returns its text without underscores.
fn scan_num(b: &[u8], i: &mut usize) -> Option<String> {
    let start = *i;
    let mut j = *i;
    let digits = |j: &mut usize| -> bool {
        let s = *j;
        while *j < b.len() && (b[*j].is_ascii_digit() || (b[*j] == b'_' && *j > s && *j + 1 < b.len() && b[*j + 1].is_ascii_digit())) {
            *j += 1;
        }
        *j > s
    };
    if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
        j += 1;
    }
    if !digits(&mut j) {
        return None;
    }
    if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() {
        j += 1;
        digits(&mut j);
    }
    if j < b.len() && (b[j] == b'e' || b[j] == b'E') {
        let mut k = j + 1;
        if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
            k += 1;
        }
        if digits(&mut k) {
            j = k;
        }
    }
    if j + 1 < b.len() && b[j] == b'/' && b[j + 1].is_ascii_digit() {
        let mut k = j + 1;
        digits(&mut k);
        j = k;
    }
    *i = j;
    Some(String::from_utf8_lossy(&b[start..j]).replace('_', ""))
}
fn num_value(th: &mut Thread, t: &str) -> R {
    if t.contains('/') {
        let k = vm().c.kernel;
        return call_str(th, k, "Rational", &[str_from(t)]);
    }
    if t.contains('.') || t.contains('e') || t.contains('E') {
        return Ok(float_new(t.parse::<f64>().unwrap_or(0.0)));
    }
    Ok(match t.parse::<i64>() {
        Ok(n) => Value::fixnum(n),
        Err(_) => int_from_big(t.parse::<num_bigint::BigInt>().unwrap_or_default()),
    })
}
/// CRuby read_comp: "a", "bi", "a+bi", "a-i", "m@arg" (units i/I/j/J). Returns the parts
/// and whether the whole string (but trailing blanks) was consumed.
fn parse_complex(th: &mut Thread, st: &[u8]) -> R<Option<((Value, Value), bool)>> {
    let b = st;
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let unit = |b: &[u8], i: usize| i < b.len() && matches!(b[i], b'i' | b'I' | b'j' | b'J');
    let finish = |b: &[u8], mut i: usize| {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        i == b.len()
    };
    // a lone imaginary unit: "i", "-i"
    {
        let mut k = i;
        let neg = k < b.len() && b[k] == b'-';
        if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
            k += 1;
        }
        if unit(b, k) {
            return Ok(Some(((Value::fixnum(0), Value::fixnum(if neg { -1 } else { 1 })), finish(b, k + 1))));
        }
    }
    let Some(n1) = scan_num(b, &mut i) else { return Ok(None) };
    let v1 = num_value(th, &n1)?;
    if i < b.len() && b[i] == b'@' {
        let mut k = i + 1;
        let Some(n2) = scan_num(b, &mut k) else { return Ok(Some(((v1, Value::fixnum(0)), false))) };
        let v2 = num_value(th, &n2)?;
        let c = vm().c.complex;
        let p = call_str(th, c, "polar", &[v1, v2])?;
        let (re, im) = parts(p);
        return Ok(Some(((re, im), finish(b, k))));
    }
    if unit(b, i) {
        return Ok(Some(((Value::fixnum(0), v1), finish(b, i + 1))));
    }
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        let neg = b[i] == b'-';
        let mut k = i + 1;
        if unit(b, k) {
            return Ok(Some(((v1, Value::fixnum(if neg { -1 } else { 1 })), finish(b, k + 1))));
        }
        let save = k;
        if let Some(n2) = scan_num(b, &mut k) {
            if unit(b, k) && !n2.starts_with('+') && !n2.starts_with('-') {
                let t = if neg { format!("-{}", n2) } else { n2 };
                let v2 = num_value(th, &t)?;
                return Ok(Some(((v1, v2), finish(b, k + 1))));
            }
        }
        let _ = save;
        return Ok(Some(((v1, Value::fixnum(0)), false)));
    }
    Ok(Some(((v1, Value::fixnum(0)), finish(b, i))))
}
fn k_complex(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let exc = crate::kernel::exception_kw(th, kw)?;
    if a.iter().any(|x| x.is_nil()) {
        return if exc { Err(th.type_error("can't convert nil into Complex")) } else { Ok(Value::NIL) };
    }
    for &x in a.iter() {
        // string_to_c_strict: rb_must_asciicompat raises even with exception: false
        if is_string(x) {
            let enc = str_enc(x);
            if !enc_info(enc).ascii {
                return Err(th.raise(crate::string::compat_error_class(), format!("ASCII incompatible encoding: {}", enc_info(enc).name)));
            }
        }
    }
    if a.len() == 2 && !is_string(a[0]) && !is_numeric_v(a[0]) && is_numeric_v(a[1]) {
        return Err(th.type_error("not a real"));
    }
    if is_string(a[0]) && a.len() == 1 {
        let st = rstr(a[0]).s.clone();
        if st.contains(&0) {
            return if exc { Err(th.arg_error("string contains null byte")) } else { Ok(Value::NIL) };
        }
        return match parse_complex(th, &st)? {
            Some(((r, i), true)) => Ok(cpx_new(r, i)),
            _ if !exc => Ok(Value::NIL),
            _ => Err(th.arg_error(format!("invalid value for convert(): {}", str_inspect(a[0])))),
        };
    }
    for &x in a.iter() {
        if x.is_nil() {
            return Err(th.type_error("can't convert nil into Complex"));
        }
    }
    let r = complex_convert(th, &a);
    match r {
        Err(_) if !exc && th.exception_pending() => {
            th.clear_pending();
            Ok(Value::NIL)
        }
        r => r,
    }
}
fn is_numeric_v(v: Value) -> bool {
    is_a(v, vm().c.numeric)
}
fn real_p(th: &mut Thread, v: Value) -> R<bool> {
    if is_complex(v) {
        return Ok(false);
    }
    Ok(call_str(th, v, "real?", &[])?.truthy())
}
/// nucomp_s_convert for non-String arguments.
fn complex_convert(th: &mut Thread, a: &[Value]) -> R {
    let conv = |th: &mut Thread, v: Value| -> R {
        if is_string(v) {
            let st = rstr(v).s.clone();
            return match parse_complex(th, &st)? {
                Some(((r, i), true)) => Ok(cpx_new(r, i)),
                _ => Err(th.arg_error(format!("invalid value for convert(): {}", str_inspect(v)))),
            };
        }
        Ok(v)
    };
    let a1 = conv(th, a[0])?;
    if a.len() == 1 {
        if is_complex(a1) {
            return Ok(a1);
        }
        if is_numeric_v(a1) {
            if !real_p(th, a1)? {
                return Ok(a1);
            }
            return Ok(cpx_new(a1, Value::fixnum(0)));
        }
        if respond_to(a1, intern("to_c"), true) {
            return call_str(th, a1, "to_c", &[]);
        }
        return Err(th.type_error(format!("can't convert {} into Complex", class_name(obj_class(a1)))));
    }
    let a2 = conv(th, a[1])?;
    if !is_numeric_v(a1) || !is_numeric_v(a2) {
        return Err(th.type_error("not a real"));
    }
    if !real_p(th, a1)? || !real_p(th, a2)? {
        let i = cpx_new(Value::fixnum(0), Value::fixnum(1));
        let bi = call_str(th, a2, "*", &[i])?;
        return call_str(th, a1, "+", &[bi]);
    }
    Ok(cpx_new(a1, a2))
}
fn c_s_rect(th: &mut Thread, _c: Value, a: &[Value], _b: Value) -> R {
    check_args(th, a, 1, 2)?;
    let re = real_component(th, a[0])?;
    let im = if a.len() > 1 { real_component(th, a[1])? } else { Value::fixnum(0) };
    Ok(cpx_new(re, im))
}
fn common_denominator(th: &mut Thread, s: Value) -> R<(Value, Value, Value)> {
    let (re, im) = parts(s);
    let x = call_str(th, re, "denominator", &[])?;
    let y = call_str(th, im, "denominator", &[])?;
    Ok((op(th, x, "lcm", y)?, x, y))
}
pub fn str_to_c(th: &mut Thread, s: Value) -> R {
    let enc = crate::string::enc_info(str_enc(s));
    if !enc.ascii {
        return Err(th.raise(crate::string::compat_error_class(), format!("ASCII incompatible encoding: {}", enc.name)));
    }
    let st = rstr(s).s.clone();
    Ok(match parse_complex(th, &st)? {
        Some(((r, i), _)) => cpx_new(r, i),
        None => cpx_new(Value::fixnum(0), Value::fixnum(0)),
    })
}
pub fn init() {
    let c = vm().c.complex;
    let _ = undef_method(singleton_class_of(c).unwrap(), sym::NEW);
    def_mf(vm().c.kernel, "Complex", -1, k_complex);
    def_s(c, "rectangular", -1, c_s_rect);
    def_s(c, "rect", -1, c_s_rect);
    def_s(c, "polar", -1, |th, _, a, _| {
        check_args(th, a, 1, 2)?;
        let radius = real_component(th, a[0])?;
        if a.len() == 1 {
            return Ok(cpx_new(radius, float_new(0.0)));
        }
        let angle = real_component(th, a[1])?;
        if angle == Value::fixnum(0) {
            return Ok(cpx_new(radius, float_new(0.0)));
        }
        let r = expect_f64(th, radius)?;
        let t = expect_f64(th, angle)?;
        Ok(cpx_new(float_new(r * t.cos()), float_new(r * t.sin())))
    });
    const_set(c, intern("I"), cpx_new(Value::fixnum(0), Value::fixnum(1)));
    def(c, "real", 0, |_, s, _, _| Ok(parts(s).0));
    def(c, "imaginary", 0, |_, s, _, _| Ok(parts(s).1));
    def(c, "imag", 0, |_, s, _, _| Ok(parts(s).1));
    def(c, "rectangular", 0, |_, s, _, _| { let (a, b) = parts(s); Ok(ary_new(vec![a, b])) });
    def(c, "rect", 0, |_, s, _, _| { let (a, b) = parts(s); Ok(ary_new(vec![a, b])) });
    def(c, "real?", 0, |_, _, _, _| Ok(Value::FALSE));
    def(c, "denominator", 0, |th, s, _, _| Ok(common_denominator(th, s)?.0));
    def(c, "numerator", 0, |th, s, _, _| {
        let (re, im) = parts(s);
        let (d, x, y) = common_denominator(th, s)?;
        let scale = |th: &mut Thread, v: Value, denominator: Value| -> R {
            let n = call_str(th, v, "numerator", &[])?;
            let factor = op(th, d, "/", denominator)?;
            op(th, n, "*", factor)
        };
        Ok(cpx_new(scale(th, re, x)?, scale(th, im, y)?))
    });
    def(c, "+", 1, |th, s, a, _| addsub(th, s, a[0], "+"));
    def(c, "-", 1, |th, s, a, _| addsub(th, s, a[0], "-"));
    def(c, "*", 1, |th, s, a, _| mul(th, s, a[0]));
    def(c, "/", 1, |th, s, a, _| div(th, s, a[0]));
    alias_method(main_thread(), c, intern("quo"), intern("/")).ok();
    def(c, "fdiv", 1, |th, s, a, _| { let (x, y) = parts(s); let f = expect_f64(th, a[0])?; let (x, y) = (expect_f64(th, x)?, expect_f64(th, y)?); Ok(cpx_new(float_new(x / f), float_new(y / f))) });
    def(c, "**", 1, |th, s, a, _| pow(th, s, a[0]));
    def(c, "-@", 0, |th, s, _, _| { let (a, b) = parts(s); let a = call_str(th, a, "-@", &[])?; let b = call_str(th, b, "-@", &[])?; Ok(cpx_new(a, b)) });
    def(c, "==", 1, |th, s, a, _| Ok(bool_v(c_eq(th, s, a[0])?)));
    def(c, "<=>", 1, |th, s, a, _| {
        let (x, y) = parts(s);
        if !is_zero_exact(y) {
            return Ok(Value::NIL);
        }
        let (ox, oy) = parts(a[0]);
        if is_complex(a[0]) && !is_zero_exact(oy) {
            return Ok(Value::NIL);
        }
        if !is_a(ox, vm().c.numeric) {
            return Ok(Value::NIL);
        }
        call_str(th, x, "<=>", &[ox])
    });
    def(c, "eql?", 1, |th, s, a, _| {
        // nucomp_eql_p: same part classes and ==
        if !is_complex(a[0]) {
            return Ok(Value::FALSE);
        }
        let (x, y) = parts(s);
        let (ox, oy) = parts(a[0]);
        if obj_class(x) != obj_class(ox) || obj_class(y) != obj_class(oy) {
            return Ok(Value::FALSE);
        }
        Ok(bool_v(c_eq(th, s, a[0])?))
    });
    def_private(c, "marshal_dump", 0, |_, s, _, _| { let (x, y) = parts(s); Ok(ary_new(vec![x, y])) });
    for n in ["positive?", "negative?"] {
        undef_method(c, intern(n));
    }
    def(c, "hash", 0, |th, s, _, _| {
        let (x, y) = parts(s);
        let hx = call_str(th, x, "hash", &[])?;
        let hy = call_str(th, y, "hash", &[])?;
        let h = (hx.0.wrapping_mul(31)) ^ hy.0 ^ 0x5bd1e995;
        Ok(Value::fixnum(((h >> 3) & 0x0fff_ffff_ffff_ffff) as i64))
    });
    def(c, "abs", 0, |th, s, _, _| Ok(float_new(abs_f(th, s)?)));
    def(c, "magnitude", 0, |th, s, _, _| Ok(float_new(abs_f(th, s)?)));
    def(c, "abs2", 0, |th, s, _, _| { let (x, y) = parts(s); let xx = op(th, x, "*", x)?; let yy = op(th, y, "*", y)?; op(th, xx, "+", yy) });
    def(c, "arg", 0, |th, s, _, _| Ok(float_new(arg_f(th, s)?)));
    def(c, "angle", 0, |th, s, _, _| Ok(float_new(arg_f(th, s)?)));
    def(c, "phase", 0, |th, s, _, _| Ok(float_new(arg_f(th, s)?)));
    def(c, "polar", 0, |th, s, _, _| { let r = abs_f(th, s)?; let t = arg_f(th, s)?; Ok(ary_new(vec![float_new(r), float_new(t)])) });
    def(c, "conjugate", 0, |th, s, _, _| { let (a, b) = parts(s); let b = call_str(th, b, "-@", &[])?; Ok(cpx_new(a, b)) });
    def(c, "conj", 0, |th, s, _, _| { let (a, b) = parts(s); let b = call_str(th, b, "-@", &[])?; Ok(cpx_new(a, b)) });
    def(c, "to_c", 0, |_, s, _, _| Ok(s));
    def(c, "to_i", 0, |th, s, _, _| to_real(th, s, "Integer"));
    def(c, "to_f", 0, |th, s, _, _| to_real(th, s, "Float"));
    def(c, "to_r", 0, |th, s, _, _| to_real(th, s, "Rational"));
    def(c, "rationalize", -1, |th, s, a, _| {
        check_args(th, a, 0, 1)?;
        let (x, y) = parts(s);
        if !is_zero_exact(y) {
            let st = format(th, s, false)?;
            return Err(th.raise(vm().c.range_error, format!("can't convert {} into Rational", st)));
        }
        call_str(th, x, "rationalize", a)
    });
    def(c, "finite?", 0, |th, s, _, _| { let (a, b) = parts(s); Ok(bool_v(call_str(th, a, "finite?", &[])?.truthy() && call_str(th, b, "finite?", &[])?.truthy())) });
    def(c, "infinite?", 0, |th, s, _, _| { let (a, b) = parts(s); Ok(if call_str(th, a, "infinite?", &[])?.truthy() || call_str(th, b, "infinite?", &[])?.truthy() { Value::fixnum(1) } else { Value::NIL }) });
    def(c, "zero?", 0, |th, s, _, _| { let (a, b) = parts(s); Ok(bool_v(call_str(th, a, "zero?", &[])?.truthy() && call_str(th, b, "zero?", &[])?.truthy())) });
    def(c, "to_s", 0, |th, s, _, _| Ok(str_from(format(th, s, false)?)));
    def(c, "inspect", 0, |th, s, _, _| Ok(str_from(format!("({})", format(th, s, true)?))));
    def(c, "coerce", 1, |th, s, a, _| {
        if is_complex(a[0]) {
            return Ok(ary_new(vec![a[0], s]));
        }
        if is_a(a[0], vm().c.numeric) {
            if !is_real(th, a[0])? {
                return Err(th.type_error(format!("{} can't be coerced into Complex", class_name(obj_class(a[0])))));
            }
            return Ok(ary_new(vec![cpx_new(a[0], Value::fixnum(0)), s]));
        }
        Err(th.type_error(format!("{} can't be coerced into Complex", class_name(obj_class(a[0])))))
    });
    // Numeric side
    let n = vm().c.numeric;
    def(n, "to_c", 0, |_, s, _, _| Ok(cpx_new(s, Value::fixnum(0))));
    // compat11: NilClass#to_c is (0+0i)
    def(vm().c.nil, "to_c", 0, |_, _, _, _| Ok(cpx_new(Value::fixnum(0), Value::fixnum(0))));
    def(n, "real", 0, |_, s, _, _| Ok(s));
    def(n, "imaginary", 0, |_, _, _, _| Ok(Value::fixnum(0)));
    def(n, "imag", 0, |_, _, _, _| Ok(Value::fixnum(0)));
    def(n, "real?", 0, |_, _, _, _| Ok(Value::TRUE));
    def(n, "i", 0, |_, s, _, _| Ok(cpx_new(Value::fixnum(0), s)));
    def(n, "rectangular", 0, |_, s, _, _| Ok(ary_new(vec![s, Value::fixnum(0)])));
    def(n, "rect", 0, |_, s, _, _| Ok(ary_new(vec![s, Value::fixnum(0)])));
    def(n, "conjugate", 0, |_, s, _, _| Ok(s));
    def(n, "conj", 0, |_, s, _, _| Ok(s));
    def(n, "abs2", 0, |th, s, _, _| op(th, s, "*", s));
    let argf = |th: &mut Thread, s: Value, _a: &[Value], _b: Value| -> R {
        if is_float(s) && float_val(s).is_nan() {
            return Ok(s);
        }
        let neg = neg_sign(th, s)?;
        Ok(if neg { float_new(std::f64::consts::PI) } else { Value::fixnum(0) })
    };
    def(n, "arg", 0, argf);
    def(n, "angle", 0, argf);
    def(n, "phase", 0, argf);
    def(n, "polar", 0, |th, s, _, _| {
        let a = call_str(th, s, "abs", &[])?;
        let angle = call_str(th, s, "arg", &[])?;
        Ok(ary_new(vec![a, angle]))
    });
}

trait OrZero {
    fn or_zero(self) -> Value;
}
impl OrZero for Value {
    fn or_zero(self) -> Value {
        if self.is_nil() { Value::fixnum(0) } else { self }
    }
}
