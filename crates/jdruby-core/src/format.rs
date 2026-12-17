//! `format` / `sprintf` / `String#%`.
use jdruby_runtime::*;

fn pad(body: String, width: usize, left: bool, zero: bool, sign_len: usize) -> String {
    let n = body.chars().count();
    if n >= width {
        return body;
    }
    let fill = width - n;
    if left {
        format!("{}{}", body, " ".repeat(fill))
    } else if zero {
        let (s, rest) = body.split_at(sign_len);
        format!("{}{}{}", s, "0".repeat(fill), rest)
    } else {
        format!("{}{}", " ".repeat(fill), body)
    }
}
fn fmt_hex_float(x: f64) -> String {
    let sign = if x.is_sign_negative() { "-" } else { "" };
    if x == 0.0 {
        return format!("{}0x0p+0", sign);
    }
    let bits = x.abs().to_bits();
    let mut exp = ((bits >> 52) & 0x7ff) as i64;
    let mut mant = bits & ((1u64 << 52) - 1);
    if exp == 0 {
        // subnormal: normalize
        let shift = mant.leading_zeros() as i64 - 11;
        mant = (mant << shift) & ((1u64 << 52) - 1);
        exp = 1 - shift;
    }
    let e = exp - 1023;
    let mut hex = format!("{:013x}", mant);
    while hex.ends_with('0') {
        hex.pop();
    }
    if hex.is_empty() {
        format!("{}0x1p{:+}", sign, e)
    } else {
        format!("{}0x1.{}p{:+}", sign, hex, e)
    }
}
/// `%a` with an explicit precision (hex digits after the point), glibc rounding.
fn fmt_hex_float_prec(x: f64, p: usize, alt: bool) -> String {
    let sign = if x.is_sign_negative() { "-" } else { "" };
    let (mut lead, mut mant, e): (u64, u64, i64) = if x == 0.0 {
        (0u64, 0u64, 0i64)
    } else {
        let bits = x.abs().to_bits();
        let mut exp = ((bits >> 52) & 0x7ff) as i64;
        let mut mant = bits & ((1u64 << 52) - 1);
        if exp == 0 {
            let shift = mant.leading_zeros() as i64 - 11;
            mant = (mant << shift) & ((1u64 << 52) - 1);
            exp = 1 - shift;
        }
        (1, mant, exp - 1023)
    };
    let mut digits = format!("{:013x}", mant);
    if p < 13 {
        let shift = 52 - 4 * p as u32;
        let half = 1u64 << (shift - 1);
        let rem = mant & ((1u64 << shift) - 1);
        let mut q = mant >> shift;
        if rem >= half {
            q += 1;
        }
        if p == 0 {
            lead += q;
            digits.clear();
        } else {
            if q >> (4 * p) != 0 {
                lead += 1;
                q &= (1u64 << (4 * p)) - 1;
            }
            digits = format!("{:0w$x}", q, w = p);
        }
        mant = 0;
    } else {
        digits.extend(std::iter::repeat('0').take(p - 13));
    }
    let _ = mant;
    let e = if lead == 2 { lead = 1; e + 1 } else { e };
    let dot = if !digits.is_empty() || alt { "." } else { "" };
    format!("{}0x{}{}{}p{:+}", sign, lead, dot, digits, e)
}
fn fmt_float_g(f: f64, prec: usize, alt: bool, upper: bool) -> String {
    if f == 0.0 {
        return if alt { format!("{:.*}", prec.saturating_sub(1), 0.0) } else { "0".into() };
    }
    let p = if prec == 0 { 1 } else { prec };
    let exp = f.abs().log10().floor() as i32;
    let e = format!("{:.*e}", p - 1, f);
    let (_, ex) = e.split_once('e').unwrap();
    let exp2: i32 = ex.parse().unwrap_or(exp);
    let mut s = if exp2 < -4 || exp2 >= p as i32 {
        let (m, ex) = e.split_once('e').unwrap();
        let m = if alt { m.to_string() } else { trim_zeros(m) };
        let n: i32 = ex.parse().unwrap();
        format!("{}e{}{:02}", m, if n < 0 { '-' } else { '+' }, n.abs())
    } else {
        let s = format!("{:.*}", (p as i32 - 1 - exp2).max(0) as usize, f);
        if alt { s } else { trim_zeros(&s) }
    };
    if upper {
        s = s.to_uppercase();
    }
    s
}
fn trim_zeros(s: &str) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
}
fn fmt_exp(f: f64, prec: usize, upper: bool) -> String {
    let e = format!("{:.*e}", prec, f);
    let (m, ex) = e.split_once('e').unwrap();
    let n: i32 = ex.parse().unwrap();
    let s = format!("{}e{}{:02}", m, if n < 0 { '-' } else { '+' }, n.abs());
    if upper { s.to_uppercase() } else { s }
}

/// `*N$` at `f[i]` (a star taking argument N): Some((N, index after '$')).
fn star_pos(f: &[u8], i: usize) -> Option<(usize, usize)> {
    let st = i + 1;
    let mut j = st;
    while j < f.len() && f[j].is_ascii_digit() {
        j += 1;
    }
    if j > st && f.get(j) == Some(&b'$') {
        return Some((std::str::from_utf8(&f[st..j]).ok()?.parse().ok()?, j + 1));
    }
    None
}
/// Integer argument of %d/%x/...: to_int, else to_i (CRuby rb_Integer without strings).
fn fmt_integer(th: &mut Thread, v: Value) -> R {
    if is_integer(v) {
        return Ok(v);
    }
    if v.is_nil() {
        return Err(th.type_error("can't convert nil into Integer"));
    }
    for m in ["to_int", "to_i"] {
        if v.is_heap() && respond_to(v, intern(m), true) {
            let r = call(th, v, intern(m), &[])?;
            if is_integer(r) {
                return Ok(r);
            }
            let (c, rc) = (class_name(obj_class(v)), class_name(obj_class(r)));
            return Err(th.type_error(format!("can't convert {} to Integer ({}#{} gives {})", c, c, m, rc)));
        }
    }
    expect_integer(th, v)
}
thread_local! {
    /// Encoding of the string being built by `sprintf_enc` (negotiated at each %s/%p).
    static FMT_ENC: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}
/// sprintf for format string `f` in encoding `fenc`: the result bytes and encoding
/// (Encoding::CompatibilityError for an incompatible %s/%p argument).
pub fn sprintf_enc(th: &mut Thread, f: &[u8], fenc: u64, args: &[Value]) -> R<(Vec<u8>, u64)> {
    let saved = FMT_ENC.with(|c| c.replace(Some(fenc)));
    let r = sprintf(th, f, args);
    let e = FMT_ENC.with(|c| c.replace(saved)).unwrap_or(fenc);
    r.map(|b| (b, e))
}
fn fmt_enc_check(th: &mut Thread, out: &[u8], v: Value) -> R<()> {
    let Some(cur) = FMT_ENC.with(|c| c.get()) else { return Ok(()) };
    if !is_string(v) {
        return Ok(());
    }
    let e = str_enc(v);
    match crate::string::enc_compat_bytes(cur, out, e, &rstr(v).s) {
        Some(x) => {
            FMT_ENC.with(|c| c.set(Some(x)));
            Ok(())
        }
        None => Err(crate::string::compat_error(th, cur, e)),
    }
}
pub fn sprintf(th: &mut Thread, f: &[u8], args: &[Value]) -> R<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let ai = std::cell::Cell::new(0usize);
    let abs_used = std::cell::Cell::new(false);
    let mut i = 0;
    let hash_arg = |th: &mut Thread, name: &str, curly: bool| -> R {
        match args.first() {
            Some(&h) if is_hash(h) => match hash_get(th, h, intern(name))? {
                Some(v) => Ok(v),
                None => {
                    // CRuby: the Hash default (or default proc) before KeyError
                    let k = intern(name);
                    let d = call(th, h, intern("default"), &[k])?;
                    if !d.is_nil() {
                        return Ok(d);
                    }
                    let e = exc_new(vm().c.key_error, &if curly { format!("key{{{}}} not found", name) } else { format!("key<{}> not found", name) });
                    ivar_set_raw(e, sym::IV_KEY, k);
                    ivar_set_raw(e, sym::IV_RECV, h);
                    Err(raise_value(th, e))
                }
            },
            _ => Err(th.arg_error("one hash required")),
        }
    };
    while i < f.len() {
        let c = f[i];
        if c != b'%' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= f.len() {
            return Err(th.arg_error("incomplete format specifier; use %% (double %) instead"));
        }
        let (mut left, mut plus, mut space, mut zero, mut alt) = (false, false, false, false, false);
        let mut width: Option<usize> = None;
        let mut prec: Option<usize> = None;
        let mut named: Option<Value> = None;
        loop {
            match f.get(i) {
                Some(b'-') => left = true,
                Some(b'+') => plus = true,
                Some(b' ') => space = true,
                Some(b'0') => zero = true,
                Some(b'#') => alt = true,
                Some(b'<') | Some(b'{') => {
                    let close = if f[i] == b'<' { b'>' } else { b'}' };
                    let end = f[i..].iter().position(|&x| x == close).map(|p| p + i).ok_or_else(|| th.arg_error("malformed name - unmatched parenthesis"))?;
                    let name = String::from_utf8_lossy(&f[i + 1..end]).into_owned();
                    let v = hash_arg(th, &name, close == b'}')?;
                    if close == b'}' {
                        let s = to_s(th, v)?;
                        out.extend_from_slice(&rstr(s).s);
                        i = end + 1;
                        named = Some(Value::UNDEF);
                        break;
                    }
                    named = Some(v);
                    i = end;
                }
                _ => break,
            }
            i += 1;
        }
        if named == Some(Value::UNDEF) {
            continue;
        }
        let mut next_arg = |th: &mut Thread, named: Option<Value>| -> R {
            if let Some(v) = named {
                return Ok(v);
            }
            if abs_used.get() {
                return Err(th.arg_error(format!("unnumbered({}) mixed with numbered", ai.get() + 1)));
            }
            let v = args.get(ai.get()).copied().ok_or_else(|| th.arg_error("too few arguments"))?;
            ai.set(ai.get() + 1);
            Ok(v)
        };
        if f.get(i) == Some(&b'*') {
            // `*N$`: the width comes from argument N
            let st = i + 1;
            let mut j = st;
            while j < f.len() && f[j].is_ascii_digit() {
                j += 1;
            }
            let w = if j > st && f.get(j) == Some(&b'$') {
                let pos: usize = std::str::from_utf8(&f[st..j]).unwrap().parse().unwrap_or(0);
                if pos == 0 || pos > args.len() {
                    return Err(th.arg_error(format!("invalid index - {}$", pos)));
                }
                abs_used.set(true);
                i = j;
                args[pos - 1]
            } else {
                next_arg(th, None)?
            };
            let w = fmt_integer(th, w)?;
            let w = expect_int(th, w)?;
            if w < 0 {
                left = true;
            }
            width = Some(w.unsigned_abs() as usize);
            i += 1;
        } else {
            let st = i;
            while i < f.len() && f[i].is_ascii_digit() {
                i += 1;
            }
            if i > st {
                width = std::str::from_utf8(&f[st..i]).unwrap().parse().ok();
            }
            // `%N$...`: absolute argument position
            if i > st && f.get(i) == Some(&b'$') {
                let pos: usize = width.take().unwrap_or(0);
                if pos == 0 || pos > args.len() {
                    return Err(th.arg_error(format!("invalid index - {}$", pos)));
                }
                if ai.get() > 0 {
                    return Err(th.arg_error(format!("numbered({}) after unnumbered({})", pos, ai.get())));
                }
                abs_used.set(true);
                named = Some(args[pos - 1]);
                i += 1;
                while i < f.len() && matches!(f[i], b'-' | b'+' | b' ' | b'0' | b'#') {
                    match f[i] {
                        b'-' => left = true,
                        b'+' => plus = true,
                        b' ' => space = true,
                        b'0' => zero = true,
                        _ => alt = true,
                    }
                    i += 1;
                }
                if f.get(i) == Some(&b'*') {
                    let w = match star_pos(f, i) {
                        Some((pos, ni)) if pos >= 1 && pos <= args.len() => {
                            i = ni;
                            args[pos - 1]
                        }
                        Some((pos, _)) => return Err(th.arg_error(format!("invalid index - {}$", pos))),
                        None => {
                            i += 1;
                            next_arg(th, None)?
                        }
                    };
                    let w = fmt_integer(th, w)?;
                    let w = expect_int(th, w)?;
                    if w < 0 {
                        left = true;
                    }
                    width = Some(w.unsigned_abs() as usize);
                }
                let st2 = i;
                while i < f.len() && f[i].is_ascii_digit() {
                    i += 1;
                }
                if i > st2 {
                    width = std::str::from_utf8(&f[st2..i]).unwrap().parse().ok();
                }
            }
        }
        if f.get(i) == Some(&b'<') {
            // name between width and precision: %+15<foo>.5f
            let end = f[i..].iter().position(|&x| x == b'>').map(|p| p + i).ok_or_else(|| th.arg_error("malformed name - unmatched parenthesis"))?;
            let name = String::from_utf8_lossy(&f[i + 1..end]).into_owned();
            named = Some(hash_arg(th, &name, false)?);
            i = end + 1;
        }
        if f.get(i) == Some(&b'.') {
            i += 1;
            if f.get(i) == Some(&b'*') {
                let p = match star_pos(f, i) {
                    Some((pos, ni)) if pos >= 1 && pos <= args.len() => {
                        abs_used.set(true);
                        i = ni;
                        args[pos - 1]
                    }
                    Some((pos, _)) => return Err(th.arg_error(format!("invalid index - {}$", pos))),
                    None => {
                        i += 1;
                        next_arg(th, None)?
                    }
                };
                let p = fmt_integer(th, p)?;
                let p = expect_int(th, p)?;
                // a negative precision is ignored
                prec = if p < 0 { None } else { Some(p as usize) };
            } else {
                let st = i;
                while i < f.len() && f[i].is_ascii_digit() {
                    i += 1;
                }
                // CRuby GETNUM: a precision beyond int is "prec too big"
                let ds = std::str::from_utf8(&f[st..i]).unwrap();
                let p: u64 = if ds.is_empty() { 0 } else { ds.parse().unwrap_or(u64::MAX) };
                if p > i32::MAX as u64 {
                    return Err(th.arg_error("precision too big"));
                }
                prec = Some(p as usize);
            }
        }
        // `%*1$.*2$3$d`: the value's position after the star arguments
        {
            let st = i;
            let mut j = i;
            while j < f.len() && f[j].is_ascii_digit() {
                j += 1;
            }
            if j > st && f.get(j) == Some(&b'$') {
                let pos: usize = std::str::from_utf8(&f[st..j]).unwrap().parse().unwrap_or(0);
                if pos == 0 || pos > args.len() {
                    return Err(th.arg_error(format!("invalid index - {}$", pos)));
                }
                abs_used.set(true);
                named = Some(args[pos - 1]);
                i = j + 1;
            }
        }
        if f.get(i) == Some(&b'{') {
            // `%-10.3{name}`: like %s of the value's to_s, with flags/width/precision
            let end = f[i..].iter().position(|&x| x == b'}').map(|p| p + i).ok_or_else(|| th.arg_error("malformed name - unmatched parenthesis"))?;
            let name = String::from_utf8_lossy(&f[i + 1..end]).into_owned();
            let v = hash_arg(th, &name, true)?;
            let mut s = to_s_string(th, v)?;
            if let Some(p) = prec {
                s = s.chars().take(p).collect();
            }
            out.extend_from_slice(pad(s, width.unwrap_or(0), left, false, 0).as_bytes());
            i = end + 1;
            continue;
        }
        if f.get(i) == Some(&b'<') {
            let end = f[i..].iter().position(|&x| x == b'>').map(|p| p + i).unwrap_or(f.len() - 1);
            let name = String::from_utf8_lossy(&f[i + 1..end]).into_owned();
            named = Some(hash_arg(th, &name, false)?);
            i = end + 1;
        }
        let conv = match f.get(i) {
            Some(&x) => x,
            None => return Err(th.arg_error("malformed format string - %")),
        };
        i += 1;
        let w = width.unwrap_or(0);
        let piece: String = match conv {
            b'%' => "%".into(),
            b'c' => {
                let v = next_arg(th, named)?;
                let v = if !is_string(v) && v.is_heap() && respond_to(v, intern("to_str"), true) { call(th, v, intern("to_str"), &[])? } else { v };
                // an Integer code point in a non-UTF-8 format string: the character in that
                // encoding (US-ASCII > 127: RangeError; multibyte: big-endian bytes, CRuby
                // rb_enc_mbcput), not a UTF-8 character
                let fe = FMT_ENC.with(|c| c.get()).filter(|&e| e != ENC_UTF8 && e != ENC_BINARY);
                if let (Some(e), false) = (fe, is_string(v)) {
                    let cp = expect_int(th, v)?;
                    let info = crate::string::enc_info(e);
                    let bytes: Vec<u8> = if info.name == "US-ASCII" {
                        if !(0..0x80).contains(&cp) {
                            return Err(th.raise(vm().c.range_error, format!("{} out of char range", cp)));
                        }
                        vec![cp as u8]
                    } else if info.ascii && crate::string::mb_kind(e) != crate::string::MbKind::Utf8 {
                        let single = crate::string::mb_kind(e) == crate::string::MbKind::Single;
                        if cp < 0 || cp > 0xFFFF_FFFF || (single && cp > 0xFF) {
                            return Err(th.raise(vm().c.range_error, format!("{} out of char range", cp)));
                        }
                        let be = (cp as u32).to_be_bytes();
                        let k = be.iter().position(|&x| x != 0).unwrap_or(3);
                        be[k..].to_vec()
                    } else {
                        Vec::new()
                    };
                    if !bytes.is_empty() {
                        let fill = w.saturating_sub(1);
                        if !left {
                            out.extend(std::iter::repeat_n(b' ', fill));
                        }
                        out.extend_from_slice(&bytes);
                        if left {
                            out.extend(std::iter::repeat_n(b' ', fill));
                        }
                        continue;
                    }
                }
                let s = if is_string(v) { str_lossy(v).chars().next().map(|c| c.to_string()).unwrap_or_default() } else { char::from_u32(expect_int(th, v)? as u32).map(|c| c.to_string()).unwrap_or_default() };
                pad(s, w, left, false, 0)
            }
            b's' | b'p' => {
                let v = next_arg(th, named)?;
                // %s: the argument's to_s String (rb_obj_as_string) takes part in the
                // encoding negotiation, also for non-String arguments
                let sv = if conv == b's' && is_string(v) {
                    v
                } else if conv == b's' && v.is_heap() {
                    let s = to_s(th, v)?;
                    if is_string(s) { s } else { Value::NIL }
                } else {
                    Value::NIL
                };
                fmt_enc_check(th, &out, sv)?;
                // a String argument that is binary or not valid UTF-8 goes in byte for byte,
                // width and precision in bytes (CRuby rb_str_format appends the bytes; the
                // String-based path below would replace them: puma's CommonLogger escapes them)
                if !sv.is_nil() && (str_enc(sv) == ENC_BINARY || std::str::from_utf8(&rstr(sv).s).is_err()) {
                    let mut b = rstr(sv).s.clone();
                    if let Some(p) = prec {
                        b.truncate(p);
                    }
                    let fill = w.saturating_sub(b.len());
                    if !left {
                        out.extend(std::iter::repeat_n(b' ', fill));
                    }
                    out.extend_from_slice(&b);
                    if left {
                        out.extend(std::iter::repeat_n(b' ', fill));
                    }
                    continue;
                }
                let mut s = if !sv.is_nil() { str_lossy(sv) } else if conv == b's' { to_s_string(th, v)? } else { inspect_str(th, v)? };
                if let Some(p) = prec {
                    s = s.chars().take(p).collect();
                }
                pad(s, w, left, false, 0)
            }
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'b' | b'B' => {
                let v = next_arg(th, named)?;
                let v = if is_float(v) { f64_to_int(float_val(v).floor()).unwrap_or(Value::fixnum(0)) } else if is_string(v) { let k = vm().c.kernel; call(th, k, intern("Integer"), &[v])? } else { fmt_integer(th, v)? };
                let neg = int_is_neg(v);
                let mag = big_abs(v);
                let radix = match conv {
                    b'x' | b'X' => 16,
                    b'o' => 8,
                    b'b' | b'B' => 2,
                    _ => 10,
                };
                // CRuby: negative x/o/b without '+'/' ' use two's complement "..f01"
                let twos = neg && radix != 10 && !plus && !space;
                let mut digits = if twos {
                    let mag_s = int_to_s(mag, radix);
                    let d = mag_s.len() as u32 + 1;
                    let modv = num_bigint::BigInt::from(radix as u32).pow(d);
                    let v2 = modv + big_of(v);
                    let mut s = v2.to_str_radix(radix as u32);
                    while s.len() < d as usize {
                        s.insert(0, '0');
                    }
                    let maxd = std::char::from_digit(radix as u32 - 1, radix as u32).unwrap();
                    while s.len() > 1 && s.starts_with(maxd) && s[1..].starts_with(maxd) {
                        s.remove(0);
                    }
                    s
                } else {
                    int_to_s(mag, radix)
                };
                if conv == b'X' {
                    digits = digits.to_uppercase();
                }
                let neg = neg && !twos;
                if twos {
                    let maxd = if conv == b'X' { std::char::from_digit(radix as u32 - 1, radix as u32).unwrap().to_ascii_uppercase() } else { std::char::from_digit(radix as u32 - 1, radix as u32).unwrap() };
                    if let Some(p) = prec {
                        while digits.len() + 2 < p {
                            digits.insert(0, maxd);
                        }
                    } else if zero && !left && w > digits.len() + 2 {
                        let want = w - 2 - if alt { 2 } else { 0 };
                        while digits.len() < want {
                            digits.insert(0, maxd);
                        }
                    }
                    digits = format!("..{}", digits);
                }
                // C printf: an explicit precision of 0 prints no digits for the value 0
                if prec == Some(0) && int_is_zero(v) && !(alt && conv == b'o') {
                    digits.clear();
                }
                if let Some(p) = prec {
                    if digits.len() < p {
                        digits = format!("{}{}", "0".repeat(p - digits.len()), digits);
                    }
                }
                let prec = if twos { None } else { prec };
                let prefix = if alt && !int_is_zero(v) {
                    match conv {
                        b'x' => "0x",
                        b'X' => "0X",
                        b'o' if twos => "",
                        b'o' => "0",
                        b'b' => "0b",
                        b'B' => "0B",
                        _ => "",
                    }
                } else {
                    ""
                };
                let sign = if neg { "-" } else if plus { "+" } else if space { " " } else { "" };
                let body = format!("{}{}{}", sign, prefix, digits);
                pad(body, w, left, zero && prec.is_none(), sign.len() + prefix.len())
            }
            b'f' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                let v = next_arg(th, named)?;
                let x = if is_float(v) || is_integer(v) { expect_f64(th, v)? } else { let k = vm().c.kernel; let fv = call(th, k, intern("Float"), &[v])?; expect_f64(th, fv)? };
                let p = prec.unwrap_or(6);
                let body = if x.is_nan() {
                    "NaN".to_string()
                } else if x.is_infinite() {
                    if x > 0.0 { "Inf".into() } else { "-Inf".into() }
                } else {
                    match conv {
                        b'f' => { let s = format!("{:.*}", p, x); if alt && p == 0 { s + "." } else { s } }
                        b'e' | b'E' => { let s = fmt_exp(x, p, conv == b'E'); if alt && !s.contains('.') { s.replacen(if conv == b'E' { 'E' } else { 'e' }, if conv == b'E' { ".E" } else { ".e" }, 1) } else { s } }
                        b'a' | b'A' => {
                            let s = match prec {
                                Some(p) => fmt_hex_float_prec(x, p, alt),
                                None if alt && !fmt_hex_float(x).contains('.') => fmt_hex_float(x).replacen('p', ".p", 1),
                                None => fmt_hex_float(x),
                            };
                            if conv == b'A' { s.to_uppercase() } else { s }
                        }
                        _ => { let s = fmt_float_g(x, p, alt, conv == b'G'); if alt && !s.contains('.') { match s.find(['e', 'E']) { Some(k) => format!("{}.{}", &s[..k], &s[k..]), None => s + "." } } else { s } }
                    }
                };
                let body = if !body.starts_with('-') && (plus || space) && !x.is_nan() { format!("{}{}", if plus { "+" } else { " " }, body) } else { body };
                let sl = if body.starts_with(['-', '+', ' ']) { 1 } else { 0 };
                let sl = if matches!(conv, b'a' | b'A') && body[sl..].starts_with(['0']) && x.is_finite() { sl + 2 } else { sl };
                pad(body, w, left, zero && x.is_finite(), sl)
            }
            _ => return Err(th.arg_error(format!("malformed format string - %{}", conv as char))),
        };
        out.extend_from_slice(piece.as_bytes());
    }
    let unused = ai.get() < args.len() && !abs_used.get() && !(args.len() == 1 && is_hash(args[0]) && ai.get() == 0);
    if unused && gvar_raw("$DEBUG").truthy() {
        return Err(th.arg_error("too many arguments for format string"));
    }
    if unused && gvar_raw("$VERBOSE") == Value::TRUE {
        let m = str_from("warning: too many arguments for format string\n");
        let w = vm().c.warning;
        call(th, w, intern("warn"), &[m])?;
    }
    Ok(out)
}
