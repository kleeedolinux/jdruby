//! Helpers shared by the core classes.
use jdruby_runtime::*;

#[inline]
pub fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).copied().unwrap_or(Value::NIL)
}
#[inline]
pub fn argo(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied()
}
pub fn s(x: impl AsRef<str>) -> Value {
    str_from(x)
}
pub fn bool_v(b: bool) -> Value {
    Value::from_bool(b)
}
pub fn fix(i: i64) -> Value {
    int_from_i64(i)
}
pub fn usz(i: usize) -> Value {
    int_from_i64(i as i64)
}
/// Keyword hash at the end of `a` (only when the call passed keywords).
pub fn kwargs(th: &mut Thread, a: &[Value]) -> (Vec<Value>, Option<Value>) {
    let kw = th.take_kw();
    if kw {
        if let Some(&h) = a.last() {
            if is_hash(h) {
                return (a[..a.len() - 1].to_vec(), Some(h));
            }
        }
    }
    (a.to_vec(), None)
}
pub fn kw_get(th: &mut Thread, h: Option<Value>, name: &str) -> R<Option<Value>> {
    match h {
        Some(h) => hash_get(th, h, intern(name)),
        None => Ok(None),
    }
}

fn push_u_escape(out: &mut String, c: u32) {
    if c < 0x10000 {
        out.push_str(&format!("\\u{:04X}", c));
    } else {
        out.push_str(&format!("\\u{{{:X}}}", c));
    }
}
pub fn symbol_encoding(sym: Value) -> u64 {
    sym_enc(sym).unwrap_or_else(|| if sym_bytes(sym).is_ascii() { ENC_ASCII } else { ENC_UTF8 })
}

pub fn inspect_encoding() -> u64 {
    let e = crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed);
    if crate::string::enc_info(e).ascii { e } else { ENC_ASCII }
}

/// CRuby `String#inspect`.
pub fn str_inspect_bytes(b: &[u8], enc: u64) -> String {
    let name = crate::string::enc_info(enc).name;
    if let Some(w) = wide_unit(name) {
        return str_inspect_wide(b, w);
    }
    if crate::string::enc_info(enc).dummy {
        // dummy (BOM-dependent) encodings: CRuby escapes every byte
        let mut out = String::from("\"");
        for &c in b {
            out.push_str(&format!("\\x{:02X}", c));
        }
        out.push('"');
        return out;
    }
    let mut out = String::with_capacity(b.len() + 2);
    out.push('"');
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        match c {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            0x0c => out.push_str("\\f"),
            0x0b => out.push_str("\\v"),
            0x08 => out.push_str("\\b"),
            0x07 => out.push_str("\\a"),
            0x1b => out.push_str("\\e"),
            b'#' if matches!(next, Some(b'{') | Some(b'$') | Some(b'@')) => out.push_str("\\#"),
            0x20..=0x7e => out.push(c as char),
            _ if c < 0x80 => {
                if enc == ENC_UTF8 { push_u_escape(&mut out, c as u32) } else { out.push_str(&format!("\\x{:02X}", c)) }
            }
            _ => {
                if enc == ENC_UTF8 {
                    let len = utf8_len(c);
                    if len > 1 && i + len <= b.len() {
                        if let Ok(st) = std::str::from_utf8(&b[i..i + len]) {
                            let ch = st.chars().next().unwrap();
                            if ch.is_control() || ch as u32 == 0xfeff || inspect_encoding() != ENC_UTF8 {
                                push_u_escape(&mut out, ch as u32);
                            } else {
                                out.push(ch);
                            }
                            i += len;
                            continue;
                        }
                    }
                } else if crate::string::mb_kind(enc) != crate::string::MbKind::Single && enc != ENC_BINARY {
                    // a valid multibyte character of another encoding (EUC-JP, Shift_JIS...):
                    // CRuby rb_str_buf_cat_escaped_char writes its code point as \x{HEX}
                    let len = crate::string::enc_char_len(enc, b, i);
                    if len > 1 && i + len <= b.len() && crate::string::enc_valid(&b[i..i + len], enc) {
                        let cp = b[i..i + len].iter().fold(0u32, |a, &x| (a << 8) | x as u32);
                        out.push_str(&format!("\\x{{{:X}}}", cp));
                        i += len;
                        continue;
                    }
                }
                out.push_str(&format!("\\x{:02X}", c));
            }
        }
        i += 1;
    }
    out.push('"');
    out
}
/// (code unit bytes, big endian) of UTF-16LE/BE and UTF-32LE/BE.
fn wide_unit(name: &str) -> Option<(usize, bool)> {
    match name {
        "UTF-16LE" => Some((2, false)),
        "UTF-16BE" => Some((2, true)),
        "UTF-32LE" => Some((4, false)),
        "UTF-32BE" => Some((4, true)),
        _ => None,
    }
}
/// String#inspect of an ASCII-incompatible Unicode string (CRuby rb_str_inspect, result in
/// an ASCII-compatible encoding): printable ASCII literal, other characters \uXXXX,
/// invalid units \xNN per byte (rspec-expectations eq messages for UTF-16LE).
fn str_inspect_wide(b: &[u8], (w, be): (usize, bool)) -> String {
    render_wide(b, (w, be), true)
}
fn render_wide(b: &[u8], (w, be): (usize, bool), quote: bool) -> String {
    let unit = |i: usize| -> u32 {
        let s = &b[i..i + w];
        if w == 2 {
            if be { u16::from_be_bytes([s[0], s[1]]) as u32 } else { u16::from_le_bytes([s[0], s[1]]) as u32 }
        } else if be {
            u32::from_be_bytes([s[0], s[1], s[2], s[3]])
        } else {
            u32::from_le_bytes([s[0], s[1], s[2], s[3]])
        }
    };
    let mut chars: Vec<Result<u32, std::ops::Range<usize>>> = vec![];
    let mut i = 0;
    while i < b.len() {
        if i + w > b.len() {
            chars.push(Err(i..b.len()));
            break;
        }
        let u = unit(i);
        if w == 2 && (0xd800..0xdc00).contains(&u) {
            if i + 4 <= b.len() {
                let lo = unit(i + 2);
                if (0xdc00..0xe000).contains(&lo) {
                    chars.push(Ok(0x10000 + ((u - 0xd800) << 10) + (lo - 0xdc00)));
                    i += 4;
                    continue;
                }
            }
            chars.push(Err(i..i + 2));
            i += 2;
            continue;
        }
        if (w == 2 && (0xdc00..0xe000).contains(&u)) || (w == 4 && (u > 0x10ffff || (0xd800..0xe000).contains(&u))) {
            chars.push(Err(i..i + w));
        } else {
            chars.push(Ok(u));
        }
        i += w;
    }
    let mut out = if quote { String::from("\"") } else { String::new() };
    for (k, c) in chars.iter().enumerate() {
        match c {
            Err(r) => {
                for &x in &b[r.clone()] {
                    out.push_str(&format!("\\x{:02X}", x));
                }
            }
            Ok(c) => {
                let c = *c;
                if !quote && c < 0x80 {
                    out.push(c as u8 as char);
                    continue;
                }
                let next = chars.get(k + 1).and_then(|x| x.as_ref().ok().copied());
                match c {
                    0x22 => out.push_str("\\\""),
                    0x5c => out.push_str("\\\\"),
                    0x0a => out.push_str("\\n"),
                    0x09 => out.push_str("\\t"),
                    0x0d => out.push_str("\\r"),
                    0x0c => out.push_str("\\f"),
                    0x0b => out.push_str("\\v"),
                    0x08 => out.push_str("\\b"),
                    0x07 => out.push_str("\\a"),
                    0x1b => out.push_str("\\e"),
                    0x23 if matches!(next, Some(0x7b) | Some(0x24) | Some(0x40)) => out.push_str("\\#"),
                    0x20..=0x7e => out.push(c as u8 as char),
                    _ => push_u_escape(&mut out, c),
                }
            }
        }
    }
    if quote {
        out.push('"');
    }
    out
}
/// An overridden inspect can return a string in a different encoding.
/// Preserve its existing quoting while escaping non-ASCII characters.
pub fn append_inspect(th: &mut Thread, out: &mut Vec<u8>, value: Value) -> R<()> {
    let inspected = call(th, value, sym::INSPECT, &[])?;
    let rendered = to_s(th, inspected)?;
    let enc = str_enc(rendered);
    let bytes = &rstr(rendered).s;
    if enc == inspect_encoding() || bytes.is_ascii() && crate::string::enc_info(enc).ascii {
        out.extend_from_slice(bytes);
    } else if let Some(unit) = wide_unit(crate::string::enc_info(enc).name) {
        out.extend_from_slice(render_wide(bytes, unit, false).as_bytes());
    } else {
        let mut i = 0;
        while i < bytes.len() {
            let n = crate::string::enc_char_len(enc, bytes, i);
            if bytes[i] < 0x80 {
                out.push(bytes[i]);
            } else {
                let quoted = str_inspect_bytes(&bytes[i..i + n], enc);
                out.extend_from_slice(&quoted.as_bytes()[1..quoted.len() - 1]);
            }
            i += n;
        }
    }
    Ok(())
}
pub fn utf8_len(c: u8) -> usize {
    match c {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 1,
    }
}
pub fn str_inspect(v: Value) -> String {
    str_inspect_bytes(&rstr(v).s, str_enc(v))
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}
fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}
/// Can the symbol be written without quotes?
pub fn sym_simple(b: &[u8]) -> bool {
    if b.is_empty() {
        return false;
    }
    const OPS: &[&str] = &["+", "-", "*", "/", "%", "**", "==", "===", "!=", "!", "=~", "!~", "<", "<=", ">", ">=", "<=>", "<<", ">>", "&", "|", "^", "~", "+@", "-@", "[]", "[]=", "`"];
    if let Ok(s) = std::str::from_utf8(b) {
        if OPS.contains(&s) {
            return true;
        }
    }
    let (body, _) = match b[0] {
        b'$' => {
            if b.len() == 2 && b"~*$?!@/\\;,.=:<>\"&`'+0123456789_".contains(&b[1]) {
                return true;
            }
            // $-w style option globals and $1234 back-references
            if b.len() == 3 && b[1] == b'-' && is_ident(b[2]) {
                return true;
            }
            if b.len() > 2 && b[1..].iter().all(u8::is_ascii_digit) {
                return true;
            }
            (&b[1..], 0)
        }
        b'@' => {
            if b.len() > 1 && b[1] == b'@' { (&b[2..], 0) } else { (&b[1..], 0) }
        }
        _ => (b, 1),
    };
    if body.is_empty() || !is_ident_start(body[0]) {
        return false;
    }
    let n = body.len();
    let last = body[n - 1];
    let core = if b[0] != b'$' && b[0] != b'@' && matches!(last, b'?' | b'!' | b'=') { &body[..n - 1] } else { body };
    core.iter().all(|&c| is_ident(c))
}
pub fn sym_inspect(sym: Value) -> String {
    let b = sym_bytes(sym);
    // compat12: a non-ASCII-compatible (UTF-16 ...) symbol is quoted like String#inspect
    // of its characters (rb_sym_inspect)
    if let Some(e) = sym_enc(sym).filter(|&e| !crate::string::enc_info(e).ascii) {
        return format!(":{}", str_inspect(str_from_vec(b.to_vec(), e)));
    }
    if let Some(e) = sym_enc(sym).filter(|&e| e == ENC_BINARY) {
        // a non-UTF-8 symbol: quoted, bytes escaped as in its encoding
        return format!(":{}", str_inspect_bytes(b, e));
    }
    if !b.is_ascii() && symbol_encoding(sym) != inspect_encoding() {
        return format!(":{}", str_inspect_bytes(b, symbol_encoding(sym)));
    }
    if sym_simple(b) {
        format!(":{}", String::from_utf8_lossy(b))
    } else {
        // compat11: an ASCII-only symbol is US-ASCII (control characters as \xHH, as CRuby)
        format!(":{}", str_inspect_bytes(b, if b.is_ascii() { ENC_ASCII } else { ENC_UTF8 }))
    }
}

/// Returns an Enumerator for `recv.meth(*args)` (blockless iterator call).
pub fn enum_for(th: &mut Thread, recv: Value, meth: &str, args: &[Value]) -> R {
    // keyword arguments of the blockless call (still flagged) are passed again as keywords
    let kw = th.kw && args.last().is_some_and(|h| is_hash(*h));
    let e = crate::enumerator::make_enum(th, recv, intern(meth), args.to_vec(), Value::NIL)?;
    if kw {
        th.kw = false;
        ivar_set_raw(e, intern("__kw"), Value::TRUE);
    }
    // Enumerable methods of a Lazy go through Lazy#to_enum (a Lazy comes back)
    if typed::<crate::enumerator::Lazy>(recv).is_some() {
        return call_str(th, e, "lazy", &[]);
    }
    Ok(e)
}
#[macro_export]
macro_rules! need_block {
    ($th:expr, $b:expr, $s:expr, $name:expr, $args:expr) => {
        if $b.is_nil() {
            return $crate::util::enum_for($th, $s, $name, $args);
        }
    };
}

/// Normalizes an index for a sequence of `len` (negative from the end).
pub fn norm_index(i: i64, len: usize) -> Option<usize> {
    let i = if i < 0 { i + len as i64 } else { i };
    if i < 0 { None } else { Some(i as usize) }
}
/// Resolves `range` against `len` like `rb_range_beg_len` (`err` = raise RangeError).
pub fn range_beg_len(th: &mut Thread, r: Value, len: usize) -> R<Option<(usize, usize)>> {
    let rr = rrange(r);
    let b = if rr.beg.is_nil() { 0 } else { expect_int(th, rr.beg)? };
    let e = if rr.end.is_nil() { -1 } else { expect_int(th, rr.end)? };
    let excl = rr.excl && !rr.end.is_nil();
    let len_i = len as i64;
    let b = if b < 0 { b + len_i } else { b };
    if b < 0 || b > len_i {
        return Ok(None);
    }
    let mut e = if e < 0 { e + len_i } else { e };
    if !excl {
        e += 1;
    }
    let e = e.min(len_i);
    let n = (e - b).max(0);
    Ok(Some((b as usize, n as usize)))
}
pub fn cmp_to_i(th: &mut Thread, v: Value, a: Value, b: Value) -> R<i64> {
    if v.is_fixnum() {
        return Ok(v.as_fixnum().signum());
    }
    if v.is_nil() {
        let (ca, cb) = (class_name(obj_class(a)), cmp_desc(th, b)?);
        return Err(th.arg_error(format!("comparison of {} with {} failed", ca, cb)));
    }
    if call(th, v, sym::GT, &[Value::fixnum(0)])?.truthy() {
        return Ok(1);
    }
    if call(th, v, sym::LT, &[Value::fixnum(0)])?.truthy() {
        return Ok(-1);
    }
    Ok(0)
}
/// CRuby uses inspect for special constants and the class name otherwise.
pub fn cmp_desc(th: &mut Thread, b: Value) -> R<String> {
    if !b.is_heap() || is_float(b) || is_bignum(b) {
        inspect_str(th, b)
    } else {
        Ok(class_name(obj_class(b)))
    }
}
/// `a <=> b` as an ordering; raises ArgumentError when incomparable.
pub fn compare(th: &mut Thread, a: Value, b: Value) -> R<std::cmp::Ordering> {
    use std::cmp::Ordering::*;
    if a.is_fixnum() && b.is_fixnum() {
        return Ok(a.as_fixnum().cmp(&b.as_fixnum()));
    }
    if is_string(a) && is_string(b) {
        return Ok(rstr(a).s.cmp(&rstr(b).s));
    }
    if is_float(a) && is_float(b) {
        if let Some(o) = float_val(a).partial_cmp(&float_val(b)) {
            return Ok(o);
        }
    }
    let v = call(th, a, sym::CMP, &[b])?;
    let i = cmp_to_i(th, v, a, b)?;
    Ok(if i < 0 { Less } else if i > 0 { Greater } else { Equal })
}
/// Sorts with a fallible comparator (merge sort; stable).
pub fn sort_by_fn(th: &mut Thread, v: &mut Vec<Value>, cmp: &mut dyn FnMut(&mut Thread, Value, Value) -> R<std::cmp::Ordering>) -> R<()> {
    let n = v.len();
    if n < 2 {
        return Ok(());
    }
    let mut buf = v.clone();
    let mut width = 1;
    // insertion sort small runs
    let run = 8;
    let mut i = 0;
    while i < n {
        let end = (i + run).min(n);
        for j in i + 1..end {
            let mut k = j;
            while k > i && cmp(th, v[k - 1], v[k])? == std::cmp::Ordering::Greater {
                v.swap(k - 1, k);
                k -= 1;
            }
        }
        i = end;
    }
    width = width.max(run);
    while width < n {
        let mut lo = 0;
        while lo < n {
            let mid = (lo + width).min(n);
            let hi = (lo + 2 * width).min(n);
            let (mut a, mut b, mut k) = (lo, mid, lo);
            while a < mid && b < hi {
                if cmp(th, v[a], v[b])? != std::cmp::Ordering::Greater {
                    buf[k] = v[a];
                    a += 1;
                } else {
                    buf[k] = v[b];
                    b += 1;
                }
                k += 1;
            }
            buf[k..k + mid - a].copy_from_slice(&v[a..mid]);
            k += mid - a;
            buf[k..k + hi - b].copy_from_slice(&v[b..hi]);
            lo = hi;
        }
        std::mem::swap(v, &mut buf);
        width *= 2;
    }
    Ok(())
}
/// Recursion guard for inspect of self-referential containers.
pub fn with_recursion_guard(th: &mut Thread, v: Value, on_rec: &str, f: impl FnOnce(&mut Thread) -> R) -> R {
    let _ = th;
    thread_local! { static STACK: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) }; }
    if STACK.with(|s| s.borrow().contains(&v.0)) {
        return Ok(str_from(on_rec));
    }
    STACK.with(|s| s.borrow_mut().push(v.0));
    let r = f(th);
    STACK.with(|s| s.borrow_mut().pop());
    r
}
pub fn frozen_check(th: &mut Thread, v: Value) -> R<()> {
    check_frozen(th, v)
}

/// Builds an Array by pushing each produced value immediately, so freshly
/// allocated elements are always reachable from the (stack-held) array.
pub fn ary_collect(it: impl Iterator<Item = Value>) -> Value {
    let out = ary_new(Vec::new());
    for v in it {
        ary_push(out, v);
    }
    out
}
pub fn expect_hash(th: &mut Thread, v: Value) -> R {
    match check_hash(th, v)? {
        Some(h) => Ok(h),
        None => Err(raise_conv(th, v, "Hash")),
    }
}
