//! Array#pack / String#unpack / unpack1 (CRuby directive set minus pointers/'p').
use crate::util::*;
use jdruby_runtime::*;

#[derive(Clone, Copy)]
struct Dir {
    c: u8,
    big: Option<bool>,
    count: Option<usize>,
    star: bool,
}
fn parse(th: &mut Thread, f: &[u8], pack: bool) -> R<Vec<Dir>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < f.len() {
        let c = f[i];
        i += 1;
        // C isspace: includes \v, which is_ascii_whitespace does not
        if c.is_ascii_whitespace() || c == 0x0b {
            continue;
        }
        if c == b'#' {
            while i < f.len() && f[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let mut big = None;
        let mut native = false;
        while i < f.len() && matches!(f[i], b'_' | b'!' | b'<' | b'>') {
            if !b"sSiIlLqQjJ".contains(&c) && (f[i] == b'_' || f[i] == b'!') {
                return Err(th.arg_error(format!("'{}' allowed only after types sSiIlLqQjJ", f[i] as char)));
            }
            match f[i] {
                b'<' => big = Some(false),
                b'>' => big = Some(true),
                _ => native = true,
            }
            i += 1;
        }
        // compat9: l_/L_ (and !) are the native C long: 8 bytes on x86_64-linux (CRuby)
        let c = match (native, c) {
            (true, b'l') => b'q',
            (true, b'L') => b'Q',
            _ => c,
        };
        let mut d = Dir { c, big, count: None, star: false };
        if i < f.len() && f[i] == b'*' {
            d.star = true;
            i += 1;
        } else {
            let st = i;
            while i < f.len() && f[i].is_ascii_digit() {
                i += 1;
            }
            if i > st {
                d.count = std::str::from_utf8(&f[st..i]).ok().and_then(|x| x.parse().ok());
            }
        }
        let known: &[u8] = b"aAZbBhHcCsSlLqQjJiInNvVUwdDeEfFgGmMuxX@pP";
        if !known.contains(&c) {
            let what = if pack { "pack" } else { "unpack" };
            return Err(th.arg_error(format!("unknown {} directive '{}' in '{}'", what, c as char, String::from_utf8_lossy(f))));
        }
        out.push(d);
    }
    Ok(out)
}
/// (width, signed, big-endian)
fn int_info(d: &Dir) -> Option<(usize, bool, bool)> {
    let native_big = cfg!(target_endian = "big");
    let (w, s, fixed): (usize, bool, Option<bool>) = match d.c {
        b'c' => (1, true, None),
        b'C' => (1, false, None),
        b's' => (2, true, None),
        b'S' => (2, false, None),
        b'l' => (4, true, None),
        b'L' => (4, false, None),
        b'i' => (4, true, None),
        b'I' => (4, false, None),
        b'q' | b'j' => (8, true, None),
        b'Q' | b'J' => (8, false, None),
        b'n' => (2, false, Some(true)),
        b'N' => (4, false, Some(true)),
        b'v' => (2, false, Some(false)),
        b'V' => (4, false, Some(false)),
        _ => return None,
    };
    Some((w, s, fixed.or(d.big).unwrap_or(native_big)))
}
fn float_info(c: u8) -> Option<(usize, Option<bool>)> {
    let nb = cfg!(target_endian = "big");
    Some(match c {
        b'd' | b'D' => (8, Some(nb)),
        b'f' | b'F' => (4, Some(nb)),
        b'e' => (4, Some(false)),
        b'E' => (8, Some(false)),
        b'g' => (4, Some(true)),
        b'G' => (8, Some(true)),
        _ => return None,
    })
}
const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn too_few(th: &mut Thread) -> Exc {
    th.arg_error("too few arguments")
}
/// compat9: pack's integer directives word a nil item as CRuby rb_to_int does.
fn pk_nil(th: &mut Thread, v: Value) -> R<()> {
    if v.is_nil() {
        return Err(th.type_error("no implicit conversion of nil into Integer"));
    }
    Ok(())
}
pub fn pack(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 1)?;
    let f = expect_str(th, a[0])?;
    let dirs = parse(th, &rstr(f).s.clone(), true)?;
    let items = ary_ref(s).clone();
    let idx = std::cell::Cell::new(0usize);
    // buffer: packs into (and returns) that String itself
    let buffer = match kw_get(th, kw, "buffer")? {
        Some(b) if !b.is_nil() => {
            if !is_string(b) {
                return Err(th.type_error(format!("buffer must be String, not {}", class_name(obj_class(b)))));
            }
            crate::util::frozen_check(th, b)?;
            Some(b)
        }
        _ => None,
    };
    let mut out: Vec<u8> = match buffer {
        Some(b) => rstr(b).s.clone(),
        None => Vec::new(),
    };
    let mut enc = ENC_BINARY;
    let mut first = true;
    let mut assoc: Vec<(u64, Value)> = Vec::new();
    // pack.c enc_info: only m/M/u directives keep US-ASCII
    let mut ascii = false;
    let mut other = false;
    for d in dirs {
        if matches!(d.c, b'm' | b'M' | b'u') { ascii = true; } else if d.c != b'U' { other = true; }
        let count = if d.star { usize::MAX } else { d.count.unwrap_or(1) };
        let next = |th: &mut Thread| -> R<Value> {
            let i = idx.get();
            if i >= items.len() {
                return Err(too_few(th));
            }
            idx.set(i + 1);
            Ok(items[i])
        };
        if let Some((w, _signed, big)) = int_info(&d) {
            let n = if d.star { items.len().saturating_sub(idx.get()) } else { count };
            for _ in 0..n {
                let v = next(th)?;
                let v = if is_float(v) { crate::util::fix(float_val(v) as i64) } else { v };
                pk_nil(th, v)?;
                let x = big_of(expect_integer(th, v)?);
                let (_, mut bytes) = x.to_bytes_le();
                // two's complement truncation
                let neg = x.sign() == num_bigint::Sign::Minus;
                let mut buf = vec![0u8; w];
                if neg {
                    let m = num_bigint::BigInt::from(1) << (8 * w);
                    let y = (&x % &m + &m) % &m;
                    bytes = y.to_bytes_le().1;
                }
                for (k, b) in bytes.iter().take(w).enumerate() {
                    buf[k] = *b;
                }
                if big {
                    buf.reverse();
                }
                out.extend_from_slice(&buf);
            }
            first = false;
            continue;
        }
        if let Some((w, big)) = float_info(d.c) {
            let n = if d.star { items.len().saturating_sub(idx.get()) } else { count };
            for _ in 0..n {
                let v = next(th)?;
                let f = expect_f64(th, v)?;
                let mut buf = if w == 8 { f.to_le_bytes().to_vec() } else { (f as f32).to_le_bytes().to_vec() };
                if big == Some(true) {
                    buf.reverse();
                }
                out.extend_from_slice(&buf);
            }
            first = false;
            continue;
        }
        match d.c {
            b'a' | b'A' | b'Z' => {
                let v = next(th)?;
                let b = if v.is_nil() { vec![] } else { rstr(expect_str(th, v)?).s.clone() }; // pack.c: nil packs as ""
                let w = if d.star { b.len() + if d.c == b'Z' { 1 } else { 0 } } else { d.count.unwrap_or(1) };
                let pad = if d.c == b'A' { b' ' } else { 0 };
                for k in 0..w {
                    out.push(b.get(k).copied().unwrap_or(pad));
                }
            }
            b'b' | b'B' => {
                let v = next(th)?;
                let b = if v.is_nil() { vec![] } else { rstr(expect_str(th, v)?).s.clone() }; // pack.c: nil packs as ""
                let n = if d.star || d.count.is_none() && false { b.len() } else { d.count.unwrap_or(1).min(b.len()) };
                let n = if d.star { b.len() } else { n };
                let mut byte = 0u8;
                for k in 0..n {
                    let bit = b[k] & 1;
                    if d.c == b'B' { byte |= bit << (7 - k % 8) } else { byte |= bit << (k % 8) }
                    if k % 8 == 7 {
                        out.push(byte);
                        byte = 0;
                    }
                }
                if n % 8 != 0 {
                    out.push(byte);
                }
                // pack.c: a count beyond the string pads (len - plen + 1) / 2 zero bytes
                // (the same formula as 'H'): [nil].pack("B") == "\0", ["1"].pack("B3") == "\x80\0"
                let want = if d.star { b.len() } else { d.count.unwrap_or(1) };
                for _ in 0..(want.saturating_sub(n) + 1) / 2 * usize::from(want > n) {
                    out.push(0);
                }
            }
            b'h' | b'H' => {
                let v = next(th)?;
                let b = if v.is_nil() { vec![] } else { rstr(expect_str(th, v)?).s.clone() }; // pack.c: nil packs as ""
                // pack.c 'H'/'h': alpha -> (c & 15) + 9, other -> c & 15; a count beyond the
                // string pads with zero bytes
                let want = if d.star { b.len() } else { d.count.unwrap_or(1) };
                let (n, pad) = if want > b.len() { (b.len(), (want + 1) / 2 - (b.len() + 1) / 2) } else { (want, 0) };
                let digit = |c: u8| -> u8 { if c.is_ascii_alphabetic() { ((c & 15) + 9) & 15 } else { c & 15 } };
                let mut k = 0;
                while k < n {
                    let hi = digit(b[k]);
                    let lo = if k + 1 < n { digit(b[k + 1]) } else { 0 };
                    out.push(if d.c == b'H' { hi << 4 | lo } else { lo << 4 | hi });
                    k += 2;
                }
                out.extend(std::iter::repeat_n(0u8, pad));
            }
            b'U' => {
                if first {
                    enc = ENC_UTF8;
                }
                let n = if d.star { items.len().saturating_sub(idx.get()) } else { count };
                for _ in 0..n {
                    let v = next(th)?;
                    pk_nil(th, v)?;
                    let x = expect_int(th, v)?;
                    if x < 0 {
                        return Err(th.range_error("pack(U): value out of range"));
                    }
                    // pack.c rb_uv_to_utf8: up to 6-byte forms, surrogates as is
                    let u = x as u64;
                    let nb = match u { 0..=0x7f => 1, 0x80..=0x7ff => 2, 0x800..=0xffff => 3, 0x10000..=0x1fffff => 4, 0x200000..=0x3ffffff => 5, 0x4000000..=0x7fffffff => 6, _ => return Err(th.range_error("pack(U): value out of range")) };
                    if nb == 1 {
                        out.push(u as u8);
                    } else {
                        let lead: u8 = [0, 0, 0xc0, 0xe0, 0xf0, 0xf8, 0xfc][nb];
                        out.push(lead | (u >> (6 * (nb - 1))) as u8);
                        for k in (0..nb - 1).rev() {
                            out.push(0x80 | ((u >> (6 * k)) & 0x3f) as u8);
                        }
                    }
                }
            }
            b'w' => {
                let n = if d.star { items.len().saturating_sub(idx.get()) } else { count };
                for _ in 0..n {
                    let v = next(th)?;
                    pk_nil(th, v)?;
                    let x = big_of(expect_integer(th, v)?);
                    if x.sign() == num_bigint::Sign::Minus {
                        return Err(th.arg_error("can't compress negative numbers"));
                    }
                    let mut tmp = Vec::new();
                    let mut y = x;
                    let b128 = num_bigint::BigInt::from(128);
                    loop {
                        let r: u8 = num_traits::ToPrimitive::to_u8(&(&y % &b128)).unwrap_or(0);
                        tmp.push(r | if tmp.is_empty() { 0 } else { 0x80 });
                        y = &y / &b128;
                        if num_traits::Zero::is_zero(&y) {
                            break;
                        }
                    }
                    tmp.reverse();
                    out.extend(tmp);
                }
            }
            b'm' => {
                let v = next(th)?;
                let b = rstr(expect_str(th, v)?).s.clone();
                let line = match d.count { Some(0) => usize::MAX, Some(n) if n >= 3 => n / 3 * 3, _ => 45 };
                if b.is_empty() {
                    continue;
                }
                for chunk in b.chunks(line.min(b.len().max(1))) {
                    for g in chunk.chunks(3) {
                        let x = (g[0] as u32) << 16 | (*g.get(1).unwrap_or(&0) as u32) << 8 | *g.get(2).unwrap_or(&0) as u32;
                        out.push(B64[(x >> 18) as usize & 63]);
                        out.push(B64[(x >> 12) as usize & 63]);
                        out.push(if g.len() > 1 { B64[(x >> 6) as usize & 63] } else { b'=' });
                        out.push(if g.len() > 2 { B64[x as usize & 63] } else { b'=' });
                    }
                    if line != usize::MAX {
                        out.push(b'\n');
                    }
                }
            }
            b'u' => {
                let v = next(th)?;
                let b = rstr(expect_str(th, v)?).s.clone();
                let line = match d.count { Some(n) if !d.star && n > 63 => 63, Some(n) if !d.star && n > 2 => n / 3 * 3, _ => 45 };
                for chunk in b.chunks(line) {
                    out.push(32 + chunk.len() as u8);
                    for g in chunk.chunks(3) {
                        let x = (g[0] as u32) << 16 | (*g.get(1).unwrap_or(&0) as u32) << 8 | *g.get(2).unwrap_or(&0) as u32;
                        for sh in [18, 12, 6, 0] {
                            let c = ((x >> sh) & 63) as u8;
                            out.push(if c == 0 { b'`' } else { c + 32 });
                        }
                    }
                    out.push(b'\n');
                }
            }
            b'M' => {
                let v = next(th)?;
                let st = to_s(th, v)?;
                let b = rstr(st).s.clone();
                // pack.c qpencode
                let len = if d.star || d.count.unwrap_or(0) <= 1 { 72 } else { d.count.unwrap_or(72) };
                let (mut n, mut prev) = (0usize, -1i32);
                for &c in b.iter() {
                    if c > 126 || (c < 32 && c != b'\n' && c != b'\t') || c == b'=' {
                        out.extend_from_slice(format!("={:02X}", c).as_bytes());
                        n += 3;
                        prev = -1;
                    } else if c == b'\n' {
                        if prev == b' ' as i32 || prev == b'\t' as i32 {
                            out.extend_from_slice(b"=\n");
                        }
                        out.push(b'\n');
                        n = 0;
                        prev = c as i32;
                    } else {
                        out.push(c);
                        n += 1;
                        prev = c as i32;
                    }
                    if n > len {
                        out.extend_from_slice(b"=\n");
                        n = 0;
                        prev = b'\n' as i32;
                    }
                }
                if n > 0 {
                    out.extend_from_slice(b"=\n");
                }
            }
            b'x' => out.extend(std::iter::repeat_n(0u8, if d.star { 0 } else { count })),
            b'X' => {
                let n = if d.star { 0 } else { count };
                if n > out.len() {
                    return Err(th.arg_error("X outside of string"));
                }
                out.truncate(out.len() - n);
            }
            b'@' => {
                let n = if d.star { out.len() } else { d.count.unwrap_or(1) };
                out.resize(n, 0);
            }
            b'p' | b'P' => {
                // pointers: an opaque token per string, resolved by unpack through the
                // packed string's association list (CRuby keeps the same list)
                let n = if d.c == b'P' { 1 } else if d.star { items.len().saturating_sub(idx.get()) } else { count };
                for _ in 0..n {
                    let v = next(th)?;
                    let tok = if v.is_nil() {
                        0u64
                    } else {
                        let st = expect_str(th, v)?;
                        let t = PTR_TOKEN.fetch_add(16, std::sync::atomic::Ordering::Relaxed);
                        assoc.push((t, st));
                        t
                    };
                    out.extend_from_slice(&tok.to_ne_bytes());
                }
            }
            _ => {}
        }
        first = false;
    }
    // (an empty format also gives US-ASCII: pack.c starts from US-ASCII)
    let _ = ascii;
    if !other && enc == ENC_BINARY {
        enc = ENC_ASCII;
    }
    let r = match buffer {
        Some(b) => {
            str_replace_bytes(b, &out);
            b
        }
        None => str_from_vec(out, enc),
    };
    if !assoc.is_empty() {
        let l = ary_new(assoc.iter().map(|&(t, v)| ary_new(vec![int_from_big(num_bigint::BigInt::from(t)), v])).collect());
        ivar_set_raw(r, intern(PTR_IVAR), l);
    }
    Ok(r)
}
static PTR_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x7f3a_0000_1000);
const PTR_IVAR: &str = "__packed_ptrs";
/// The string a 'p'/'P' token of `s` points to.
fn ptr_lookup(th: &mut Thread, s: Value, tok: u64) -> R<Value> {
    let l = ivar_get(s, intern(PTR_IVAR));
    if is_array(l) {
        for &e in ary_ref(l).iter() {
            let p = ary_ref(e);
            if big_of(p[0]) == num_bigint::BigInt::from(tok) {
                return Ok(p[1]);
            }
        }
    }
    Err(th.arg_error("no associated pointer"))
}
pub fn unpack(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 1)?;
    let f = expect_str(th, a[0])?;
    let dirs = parse(th, &rstr(f).s.clone(), false)?;
    let src = rstr(s).s.clone();
    let mut pos = match kw_get(th, kw, "offset")? {
        Some(o) => {
            let o = expect_int(th, o)?;
            if o < 0 {
                return Err(th.arg_error("offset can't be negative"));
            }
            if o as usize > src.len() {
                return Err(th.arg_error("offset outside of string"));
            }
            o as usize
        }
        None => 0,
    };
    let out = ary_new(vec![]);
    let emit = |th: &mut Thread, v: Value| -> R<()> {
        if b.truthy() {
            yield1(th, b, v)?;
        } else {
            ary_push(out, v);
        }
        Ok(())
    };
    for d in dirs {
        let rest = src.len().saturating_sub(pos);
        if let Some((w, signed, big)) = int_info(&d) {
            let n = if d.star { rest / w } else { d.count.unwrap_or(1) };
            for _ in 0..n {
                if pos + w > src.len() {
                    if !d.star {
                        emit(th, Value::NIL)?;
                    }
                    continue;
                }
                let mut buf = src[pos..pos + w].to_vec();
                pos += w;
                if big {
                    buf.reverse();
                }
                let mut x = num_bigint::BigInt::from_bytes_le(num_bigint::Sign::Plus, &buf);
                if signed && buf[w - 1] & 0x80 != 0 {
                    x -= num_bigint::BigInt::from(1) << (8 * w);
                }
                emit(th, int_from_big(x))?;
            }
            continue;
        }
        if let Some((w, big)) = float_info(d.c) {
            let n = if d.star { rest / w } else { d.count.unwrap_or(1) };
            for _ in 0..n {
                if pos + w > src.len() {
                    if !d.star {
                        emit(th, Value::NIL)?;
                    }
                    continue;
                }
                let mut buf = src[pos..pos + w].to_vec();
                pos += w;
                if big == Some(true) {
                    buf.reverse();
                }
                let f = if w == 8 { f64::from_le_bytes(buf.try_into().unwrap()) } else { f32::from_le_bytes(buf.try_into().unwrap()) as f64 };
                emit(th, float_new(f))?;
            }
            continue;
        }
        match d.c {
            b'p' | b'P' => {
                let n = if d.c == b'P' { 1 } else if d.star { rest / 8 } else { d.count.unwrap_or(1) };
                for _ in 0..n {
                    if pos + 8 > src.len() {
                        if d.c == b'P' || !d.star {
                            emit(th, Value::NIL)?;
                        }
                        break;
                    }
                    let tok = u64::from_ne_bytes(src[pos..pos + 8].try_into().unwrap());
                    pos += 8;
                    if tok == 0 {
                        emit(th, Value::NIL)?;
                        continue;
                    }
                    let t = ptr_lookup(th, s, tok)?;
                    let b = rstr(t).s.clone();
                    let b = match b.iter().position(|&x| x == 0) { Some(z) => b[..z].to_vec(), None => b };
                    let b = if d.c == b'P' { b[..b.len().min(d.count.unwrap_or(1))].to_vec() } else { b };
                    emit(th, str_from_vec(b, str_enc(t)))?;
                }
                continue;
            }
            b'a' | b'A' | b'Z' => {
                let w = if d.star { rest } else { d.count.unwrap_or(1).min(rest) };
                let mut v = src[pos..pos + w].to_vec();
                if d.c == b'Z' {
                    if let Some(z) = v.iter().position(|&x| x == 0) {
                        v.truncate(z);
                        pos += if d.star { z + 1 } else { w };
                    } else {
                        pos += w;
                    }
                } else {
                    pos += w;
                    if d.c == b'A' {
                        while v.last().is_some_and(|&x| x == b' ' || x == 0) {
                            v.pop();
                        }
                    }
                }
                emit(th, str_from_vec(v, ENC_BINARY))?;
            }
            b'b' | b'B' => {
                let n = if d.star { rest * 8 } else { d.count.unwrap_or(1).min(rest * 8) };
                let mut st = Vec::with_capacity(n);
                for k in 0..n {
                    let byte = src[pos + k / 8];
                    let bit = if d.c == b'B' { byte >> (7 - k % 8) & 1 } else { byte >> (k % 8) & 1 };
                    st.push(b'0' + bit);
                }
                pos += n.div_ceil(8);
                emit(th, str_from_vec(st, ENC_ASCII))?;
            }
            b'h' | b'H' => {
                let n = if d.star { rest * 2 } else { d.count.unwrap_or(1).min(rest * 2) };
                let mut st = String::with_capacity(n);
                for k in 0..n {
                    let byte = src[pos + k / 2];
                    let nib = if (d.c == b'H') == (k % 2 == 0) { byte >> 4 } else { byte & 15 };
                    st.push(char::from_digit(nib as u32, 16).unwrap());
                }
                pos += n.div_ceil(2);
                emit(th, str_from_vec(st.into_bytes(), ENC_ASCII))?;
            }
            b'U' => {
                let n = if d.star { usize::MAX } else { d.count.unwrap_or(1) };
                let mut k = 0;
                while k < n && pos < src.len() {
                    let l = utf8_len(src[pos]).min(src.len() - pos);
                    match std::str::from_utf8(&src[pos..pos + l]).ok().and_then(|x| x.chars().next()) {
                        Some(ch) => emit(th, Value::fixnum(ch as i64))?,
                        None => return Err(th.arg_error("malformed UTF-8 character")),
                    }
                    pos += l;
                    k += 1;
                }
            }
            b'w' => {
                let n = if d.star { usize::MAX } else { d.count.unwrap_or(1) };
                let mut k = 0;
                while k < n && pos < src.len() {
                    let mut x = num_bigint::BigInt::from(0);
                    while pos < src.len() {
                        let c = src[pos];
                        pos += 1;
                        x = (x << 7) + (c & 0x7f);
                        if c & 0x80 == 0 {
                            break;
                        }
                    }
                    emit(th, int_from_big(x))?;
                    k += 1;
                }
            }
            b'm' if d.count == Some(0) => {
                // strict (RFC 4648) base64: length a multiple of 4, only alphabet chars,
                // '=' padding only at the end (CRuby pack.c "invalid base64")
                let s = &src[pos..];
                let bad = |th: &mut Thread| th.arg_error("invalid base64");
                if s.len() % 4 != 0 {
                    return Err(bad(th));
                }
                let mut acc = Vec::with_capacity(s.len() / 4 * 3);
                for (gi, g) in s.chunks(4).enumerate() {
                    let last = gi + 1 == s.len() / 4;
                    let pad = g.iter().rev().take_while(|&&c| c == b'=').count();
                    if pad > 2 || pad > 0 && !last {
                        return Err(bad(th));
                    }
                    let mut x = 0u32;
                    for &c in &g[..4 - pad] {
                        let Some(v) = B64.iter().position(|&y| y == c) else { return Err(bad(th)) };
                        x = x << 6 | v as u32;
                    }
                    x <<= 6 * pad as u32;
                    let bytes3 = [(x >> 16) as u8, (x >> 8) as u8, x as u8];
                    // non-zero bits under the padding are invalid too
                    if pad == 1 && bytes3[2] != 0 || pad == 2 && (bytes3[1] != 0 || bytes3[2] != 0) {
                        return Err(bad(th));
                    }
                    acc.extend_from_slice(&bytes3[..3 - pad]);
                }
                pos = src.len();
                emit(th, str_from_vec(acc, ENC_BINARY))?;
            }
            b'm' => {
                let mut acc = Vec::new();
                let (mut buf, mut bits) = (0u32, 0);
                for &ch in &src[pos..] {
                    if ch == b'=' {
                        break;
                    }
                    let Some(dv) = B64.iter().position(|&x| x == ch) else { continue };
                    buf = buf << 6 | dv as u32;
                    bits += 6;
                    if bits >= 8 {
                        bits -= 8;
                        acc.push((buf >> bits) as u8);
                    }
                }
                pos = src.len();
                emit(th, str_from_vec(acc, ENC_BINARY))?;
            }
            b'u' => {
                let mut acc = Vec::new();
                for line in src[pos..].split(|&c| c == b'\n') {
                    if line.is_empty() {
                        continue;
                    }
                    // pack.c: data lines start with a length char in (' ', 'a'); "end" stops
                    if line[0] <= b' ' || line[0] >= b'a' {
                        break;
                    }
                    let n = ((line[0] - 32) & 63) as usize;
                    let mut got = Vec::new();
                    for g in line[1..].chunks(4) {
                        let v = |i: usize| ((*g.get(i).unwrap_or(&b'`') as u32).wrapping_sub(32)) & 63;
                        let x = v(0) << 18 | v(1) << 12 | v(2) << 6 | v(3);
                        got.extend_from_slice(&[(x >> 16) as u8, (x >> 8) as u8, x as u8]);
                    }
                    got.truncate(n);
                    acc.extend(got);
                }
                pos = src.len();
                emit(th, str_from_vec(acc, ENC_BINARY))?;
            }
            b'M' => {
                let mut acc = Vec::new();
                let mut k = pos;
                while k < src.len() {
                    if src[k] == b'=' {
                        if k + 1 < src.len() && src[k + 1] == b'\n' {
                            k += 2;
                            continue;
                        }
                        // soft line break "=\r\n" (pack.c: `if (s[1] == '\r') s++`)
                        if k + 2 < src.len() && src[k + 1] == b'\r' && src[k + 2] == b'\n' {
                            k += 3;
                            continue;
                        }
                        if k + 2 < src.len() + 0 && k + 2 <= src.len() - 1 {
                            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&src[k + 1..k + 3]).unwrap_or("x"), 16) {
                                acc.push(v);
                                k += 3;
                                continue;
                            }
                        }
                    }
                    acc.push(src[k]);
                    k += 1;
                }
                pos = src.len();
                emit(th, str_from_vec(acc, ENC_BINARY))?;
            }
            b'x' => {
                let n = if d.star { rest } else { d.count.unwrap_or(1) };
                if n > rest {
                    return Err(th.arg_error("x outside of string"));
                }
                pos += n;
            }
            b'X' => {
                // X*: back by the bytes still unread (CRuby pack.c unpack 'X')
                let n = if d.star { src.len() - pos } else { d.count.unwrap_or(1) };
                if n > pos {
                    return Err(th.arg_error("X outside of string"));
                }
                pos -= n;
            }
            b'@' => {
                // @ without a count is @0; @* is the offset "bytes still unread" (CRuby pack.c)
                let n = if d.star { src.len() - pos } else { d.count.unwrap_or(0) };
                if n > src.len() {
                    return Err(th.arg_error("@ outside of string"));
                }
                pos = n;
            }
            _ => {}
        }
    }
    Ok(if b.truthy() { Value::NIL } else { out })
}
