//! StringScanner (CRuby's ext/strscan, strscan 3.1.x API), built in as the
//! "strscan.so" feature. Matching is done on the rest of the string (from the
//! scan pointer), so `\A` and `^` match at the pointer as in CRuby.
use crate::util::*;
use jdruby_runtime::*;

pub struct Scan {
    pos: usize,
    prev: usize,
    /// absolute spans of the last successful match
    regs: Option<Vec<Option<(usize, usize)>>>,
    names: Vec<(String, usize)>,
    fixed: bool,
}
impl Scan {
    fn matched_range(&self) -> Option<(usize, usize)> {
        self.regs.as_ref()?.first().copied().flatten()
    }

    fn clear_match(&mut self) {
        self.regs = None;
        self.names.clear();
    }
}
impl Payload for Scan {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        // strscan_init_copy copies the match registers and pointers. The new
        // scanner keeps the allocator defaults for regex and fixed_anchor.
        Some(Box::new(Scan { pos: self.pos, prev: self.prev, regs: self.regs.clone(), names: vec![], fixed: false }))
    }
}
fn sc(v: Value) -> &'static mut Scan {
    typed::<Scan>(v).expect("StringScanner")
}
fn sstr(s: Value) -> Value {
    ivar_get(s, intern("__str"))
}
fn checked_string(th: &mut Thread, s: Value) -> R {
    let st = sstr(s);
    if !is_string(st) {
        return Err(th.arg_error("uninitialized StringScanner object"));
    }
    Ok(st)
}
fn sub(s: Value, a: usize, b: usize) -> Value {
    let st = sstr(s);
    let bytes = str_bytes(st);
    let (a, b) = (a.min(bytes.len()), b.min(bytes.len()));
    str_new_class(&bytes[a..b.max(a)], str_enc(st), vm().c.string)
}
fn err_class(s: Value) -> Value {
    let key = intern("__strscan_error");
    ancestors(class_of(s)).iter().map(|&c| ivar_get(c, key)).find(|&v| is_class(v)).unwrap_or(vm().c.standard_error)
}
fn scan_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Struct, Box::new(Scan { pos: 0, prev: 0, regs: None, names: vec![], fixed: false })))
}
fn option(th: &mut Thread, options: Option<Value>, key: &str) -> R<Option<Value>> {
    if let Some(h) = options {
        let _scope = root_scope();
        let pairs = hash_pairs(h);
        root_pairs(&pairs);
        let mut unknown = Vec::new();
        for (k, _) in pairs {
            if k != intern(key) {
                unknown.push(inspect_str(th, k)?);
            }
        }
        if !unknown.is_empty() {
            let plural = if unknown.len() == 1 { "" } else { "s" };
            return Err(th.arg_error(format!("unknown keyword{}: {}", plural, unknown.join(", "))));
        }
    }
    kw_get(th, options, key)
}
fn s_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    th.take_kw();
    check_args(th, &a, 1, 2)?;
    let options = if a.len() == 2 { check_hash(th, a[1])? } else { None };
    let fixed = option(th, options, "fixed_anchor")?.is_some_and(|v| v.truthy());
    let st = expect_str(th, a[0])?;
    ivar_set_raw(s, intern("__str"), st);
    sc(s).fixed = fixed;
    Ok(s)
}
/// Core of scan/skip/match?/check/scan_until/...: `head` = anchored at the pointer.
fn do_scan(th: &mut Thread, s: Value, pat: Value, advance: bool, ret_str: bool, head: bool) -> R {
    let st = checked_string(th, s)?;
    let x = sc(s);
    x.clear_match();
    let base = x.pos;
    if base > str_bytes(st).len() {
        return Ok(Value::NIL);
    }
    let found = if crate::regexp::is_regexp(pat) {
        let (spans, names) = crate::regexp::re_scan_regs(th, pat, st, base, x.fixed, head)?;
        // Even on a mismatch, named_captures exposes this pattern's keys.
        sc(s).names = names;
        spans
    } else {
        let p = expect_str(th, pat)?;
        crate::string::enc_check(th, st, p)?;
        let Some(rest) = rstr(st).s.get(base..) else { return Ok(Value::NIL) };
        let pb = &rstr(p).s[..];
        let at = if head || pb.is_empty() {
            rest.starts_with(pb).then_some(0)
        } else {
            rest.windows(pb.len()).position(|w| w == pb)
        };
        at.map(|i| vec![Some((base + i, base + i + pb.len()))])
    };
    let x = sc(s);
    match found {
        None => Ok(Value::NIL),
        Some(regs) => {
            let Some((_, end)) = regs.first().copied().flatten() else { return Ok(Value::NIL) };
            if end < base {
                return Ok(Value::NIL);
            }
            x.regs = Some(regs);
            x.prev = base;
            if advance {
                x.pos = end;
            }
            if ret_str {
                Ok(sub(s, base, end))
            } else {
                Ok(usz(end - base))
            }
        }
    }
}
fn group_index(th: &mut Thread, s: Value, k: Value) -> R<Option<usize>> {
    if !is_symbol(k) && !is_string(k) {
        let n = expect_int(th, k)?;
        let len = sc(s).regs.as_ref().map_or(0, |r| r.len()) as i64;
        let i = if n < 0 { n + len } else { n };
        return Ok(if i < 0 || i >= len { None } else { Some(i as usize) });
    }
    let name = if is_symbol(k) { sym_str(k).to_string() } else { str_lossy(k) };
    let x = sc(s);
    let mut known = false;
    for (n, i) in x.names.iter().rev() {
        if *n == name {
            known = true;
            if x.regs.as_ref().and_then(|groups| groups.get(*i)).is_some_and(Option::is_some) {
                return Ok(Some(*i));
            }
        }
    }
    if known { Ok(None) } else { Err(th.raise(vm().c.index_error, format!("undefined group name reference: {}", name))) }
}
fn s_aref(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    checked_string(th, s)?;
    if sc(s).regs.is_none() {
        return Ok(Value::NIL);
    }
    let Some(i) = group_index(th, s, a[0])? else { return Ok(Value::NIL) };
    let Some(&g) = sc(s).regs.as_ref().and_then(|groups| groups.get(i)) else { return Ok(Value::NIL) };
    Ok(match g {
        Some((p, q)) => sub(s, p, q),
        None => Value::NIL,
    })
}
fn s_inspect(_th: &mut Thread, s: Value) -> R {
    let st = sstr(s);
    let class = class_name(real_class(class_of(s)));
    if !is_string(st) {
        return Ok(str_from(format!("#<{class} (uninitialized)>")));
    }
    let b = &rstr(st).s[..];
    let pos = sc(s).pos;
    if pos >= b.len() {
        return Ok(str_from(format!("#<{class} fin>")));
    }
    let q = |v: &[u8]| str_inspect_bytes(v, ENC_BINARY);
    let mut out = format!("#<{class} {}/{}", pos, b.len());
    if pos > 0 {
        let start = pos.saturating_sub(5);
        let pre = &b[start..pos];
        let shown = if start > 0 { let mut v = b"...".to_vec(); v.extend_from_slice(pre); v } else { pre.to_vec() };
        out.push(' ');
        out.push_str(&q(&shown));
    }
    out.push_str(" @ ");
    let end = (pos + 5).min(b.len());
    let mut post = b[pos..end].to_vec();
    if end < b.len() {
        post.extend_from_slice(b"...");
    }
    out.push_str(&q(&post));
    out.push('>');
    Ok(str_from(out))
}
fn scan_int(th: &mut Thread, s: Value, base: i64) -> R {
    let st = checked_string(th, s)?;
    let x = sc(s);
    x.clear_match();
    let info = crate::string::enc_info(str_enc(st));
    if !info.ascii {
        return Err(th.raise(crate::string::compat_error_class(), format!("ASCII incompatible encoding: {}", info.name)));
    }
    let Some(rest) = rstr(st).s.get(x.pos..) else { return Ok(Value::NIL) };
    let mut prefix = usize::from(matches!(rest.first(), Some(b'+' | b'-')));
    if base == 16 && rest[prefix..].starts_with(b"0x") && rest.get(prefix + 2).is_some_and(u8::is_ascii_hexdigit) {
        prefix += 2;
    }
    let digits = rest[prefix..].iter().take_while(|b| if base == 16 { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }).count();
    if digits == 0 {
        return Ok(Value::NIL);
    }
    let len = prefix + digits;
    let text = std::str::from_utf8(&rest[..len]).unwrap();
    let Some(n) = parse_int(text, base as u32) else { return Ok(Value::NIL) };
    x.prev = x.pos;
    x.pos += len;
    x.regs = Some(vec![Some((x.prev, x.pos))]);
    Ok(int_from_big(n))
}
pub fn init() {
    vm().builtin_features.insert("strscan.so".into(), define);
}
fn define(th: &mut Thread) -> R<()> {
    let c = define_class("StringScanner", vm().c.object);
    if !is_class(c) || superclass_of(c) != vm().c.object {
        return Err(th.type_error("StringScanner must be a class derived from Object"));
    }
    let error = define_class_under(c, "Error", vm().c.standard_error);
    if !is_class(error) || !class_includes(error, vm().c.standard_error) {
        return Err(th.type_error("StringScanner::Error must be a class derived from StandardError"));
    }
    cdata(c).alloc = Some(scan_alloc);
    // The extension holds this class even if a Ruby constant is reassigned.
    ivar_set_raw(c, intern("__strscan_error"), error);
    let scan_error = intern("ScanError");
    if const_get_own(vm().c.object, scan_error).is_none() {
        const_set(vm().c.object, scan_error, error);
        jdruby_runtime::entry::deprecate_const(vm().c.object, scan_error);
    }
    const_set(c, intern("Version"), freeze(str_from("3.1.6")));
    const_set(c, intern("Id"), freeze(str_from("$Id$")));
    jdruby_runtime::entry::deprecate_const(c, intern("Id"));
    def_private(c, "initialize", -1, s_init);
    def_private(c, "initialize_copy", 1, |th, s, a, _| {
        let Some(o) = typed::<Scan>(a[0]) else { return Err(th.type_error("expected StringScanner")) };
        if s != a[0] {
            let x = sc(s);
            x.pos = o.pos;
            x.prev = o.prev;
            x.regs = o.regs.clone();
            ivar_set_raw(s, intern("__str"), sstr(a[0]));
        }
        Ok(s)
    });
    def_s(c, "must_C_version", 0, |_, s, _, _| Ok(s));
    for (n, ar, f) in [
        ("scan", 1, (|th, s, a, _| do_scan(th, s, a[0], true, true, true)) as RFn),
        ("skip", 1, |th, s, a, _| do_scan(th, s, a[0], true, false, true)),
        ("match?", 1, |th, s, a, _| do_scan(th, s, a[0], false, false, true)),
        ("check", 1, |th, s, a, _| do_scan(th, s, a[0], false, true, true)),
        ("scan_until", 1, |th, s, a, _| do_scan(th, s, a[0], true, true, false)),
        ("skip_until", 1, |th, s, a, _| do_scan(th, s, a[0], true, false, false)),
        ("exist?", 1, |th, s, a, _| do_scan(th, s, a[0], false, false, false)),
        ("check_until", 1, |th, s, a, _| do_scan(th, s, a[0], false, true, false)),
        ("search_full", 3, |th, s, a, _| do_scan(th, s, a[0], a[1].truthy(), a[2].truthy(), false)),
        ("scan_full", 3, |th, s, a, _| do_scan(th, s, a[0], a[1].truthy(), a[2].truthy(), true)),
        ("getch", 0, |th, s, _, _| {
            let st = checked_string(th, s)?;
            let b = str_bytes(st);
            let x = sc(s);
            if x.pos >= b.len() { x.clear_match(); return Ok(Value::NIL); }
            let n = crate::string::enc_char_len(str_enc(st), b, x.pos);
            let p = x.pos;
            x.prev = p;
            x.pos += n;
            x.regs = Some(vec![Some((p, p + n))]);
            x.names.clear();
            Ok(sub(s, p, p + n))
        }),
        ("get_byte", 0, |th, s, _, _| {
            let b = str_bytes(checked_string(th, s)?);
            let x = sc(s);
            if x.pos >= b.len() { x.clear_match(); return Ok(Value::NIL); }
            let p = x.pos;
            x.prev = p;
            x.pos += 1;
            x.regs = Some(vec![Some((p, p + 1))]);
            x.names.clear();
            Ok(sub(s, p, p + 1))
        }),
        ("scan_byte", 0, |th, s, _, _| {
            let b = str_bytes(checked_string(th, s)?);
            let x = sc(s);
            if x.pos >= b.len() { x.clear_match(); return Ok(Value::NIL); }
            let p = x.pos;
            let v = b[p];
            x.prev = p;
            x.pos += 1;
            x.regs = Some(vec![Some((p, p + 1))]);
            x.names.clear();
            Ok(fix(v as i64))
        }),
        ("peek_byte", 0, |th, s, _, _| { let b = str_bytes(checked_string(th, s)?); let p = sc(s).pos; Ok(if p < b.len() { fix(b[p] as i64) } else { Value::NIL }) }),
        ("peek", 1, |th, s, a, _| {
            let st = checked_string(th, s)?;
            let n = expect_int(th, a[0])?;
            let p = sc(s).pos;
            if p >= str_bytes(st).len() { return Ok(sub(s, 0, 0)); }
            if n < 0 { return Err(th.arg_error("negative string size (or size too big)")); }
            Ok(sub(s, p, p.saturating_add(n as usize)))
        }),
        ("rest", 0, |th, s, _, _| { let n = str_bytes(checked_string(th, s)?).len(); let p = sc(s).pos; Ok(sub(s, p, n)) }),
        ("rest?", 0, |th, s, _, _| Ok(bool_v(sc(s).pos < str_bytes(checked_string(th, s)?).len()))),
        ("rest_size", 0, |th, s, _, _| Ok(usz(str_bytes(checked_string(th, s)?).len().saturating_sub(sc(s).pos)))),
        ("eos?", 0, |th, s, _, _| Ok(bool_v(sc(s).pos >= str_bytes(checked_string(th, s)?).len()))),
        ("beginning_of_line?", 0, |th, s, _, _| { let p = sc(s).pos; let b = str_bytes(checked_string(th, s)?); Ok(bool_v(p == 0 || b.get(p - 1) == Some(&b'\n'))) }),
        ("pos", 0, |th, s, _, _| { checked_string(th, s)?; Ok(usz(sc(s).pos)) }),
        ("pos=", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; let len = str_bytes(checked_string(th, s)?).len() as i64; let p = if n < 0 { n + len } else { n }; if p < 0 || p > len { return Err(th.raise(vm().c.range_error, "index out of range")); } sc(s).pos = p as usize; Ok(fix(p)) }),
        ("charpos", 0, |th, s, _, _| {
            let st = checked_string(th, s)?;
            let b = str_bytes(st);
            let end = sc(s).pos.min(b.len());
            let mut i = 0;
            let mut count = 0;
            let kind = crate::string::mb_kind(str_enc(st));
            while i < end {
                i += crate::string::kind_char_len(kind, &b[..end], i);
                count += 1;
            }
            Ok(usz(count))
        }),
        ("reset", 0, |th, s, _, _| { checked_string(th, s)?; let x = sc(s); x.pos = 0; x.clear_match(); Ok(s) }),
        ("terminate", 0, |th, s, _, _| { let n = str_bytes(checked_string(th, s)?).len(); let x = sc(s); x.pos = n; x.clear_match(); Ok(s) }),
        ("unscan", 0, |th, s, _, _| { checked_string(th, s)?; let x = sc(s); if x.regs.is_none() { return Err(th.raise(err_class(s), "unscan failed: previous match record not exist")); } x.pos = x.prev; x.clear_match(); Ok(s) }),
        ("matched?", 0, |th, s, _, _| { checked_string(th, s)?; Ok(bool_v(sc(s).regs.is_some())) }),
        ("matched", 0, |th, s, _, _| { checked_string(th, s)?; Ok(sc(s).matched_range().map_or(Value::NIL, |(a, b)| sub(s, a, b))) }),
        ("matched_size", 0, |th, s, _, _| { checked_string(th, s)?; Ok(sc(s).matched_range().map_or(Value::NIL, |(a, b)| usz(b.saturating_sub(a)))) }),
        ("pre_match", 0, |th, s, _, _| { checked_string(th, s)?; Ok(sc(s).matched_range().map_or(Value::NIL, |(a, _)| sub(s, 0, a))) }),
        ("post_match", 0, |th, s, _, _| {
            let n = str_bytes(checked_string(th, s)?).len();
            Ok(sc(s).matched_range().map_or(Value::NIL, |(_, b)| sub(s, b, n)))
        }),
        ("[]", 1, s_aref),
        ("size", 0, |th, s, _, _| { checked_string(th, s)?; Ok(sc(s).regs.as_ref().map_or(Value::NIL, |r| usz(r.len()))) }),
        ("captures", 0, |th, s, _, _| { checked_string(th, s)?; let Some(r) = sc(s).regs.clone() else { return Ok(Value::NIL) }; Ok(ary_collect(r[1..].iter().map(|g| match g { Some((a, b)) => sub(s, *a, *b), None => Value::NIL }))) }),
        ("values_at", -1, |th, s, a, _| { checked_string(th, s)?; if sc(s).regs.is_none() { return Ok(Value::NIL); } let out = ary_new(vec![]); for &k in a { let v = s_aref(th, s, &[k], Value::NIL)?; ary_push(out, v); } Ok(out) }),
        ("named_captures", 0, |th, s, _, _| {
            checked_string(th, s)?;
            let h = hash_new();
            let x = sc(s);
            let names = x.names.clone();
            let regs = x.regs.clone();
            for (name, i) in names {
                let key = str_from(&name);
                let value = match regs.as_ref().and_then(|r| r.get(i).copied().flatten()) {
                    Some((a, b)) => sub(s, a, b),
                    None => Value::NIL,
                };
                if !value.is_nil() || hash_get(th, h, key)?.is_none() {
                    hash_set(th, h, key, value)?;
                }
            }
            Ok(h)
        }),
        ("string", 0, |th, s, _, _| checked_string(th, s)),
        ("string=", 1, |th, s, a, _| { let st = expect_str(th, a[0])?; ivar_set_raw(s, intern("__str"), st); let x = sc(s); x.pos = 0; x.clear_match(); Ok(st) }),
        ("concat", 1, |th, s, a, _| {
            let st = checked_string(th, s)?;
            let text = expect_str(th, a[0])?;
            call_str(th, st, "concat", &[text])?;
            Ok(s)
        }),
        ("fixed_anchor?", 0, |_, s, _, _| Ok(bool_v(sc(s).fixed))),
        ("inspect", 0, |th, s, _, _| s_inspect(th, s)),
        ("scan_integer", -1, |th, s, a, _| {
            let (args, kw) = kwargs(th, a);
            check_args(th, &args, 0, 0)?;
            let base = match option(th, kw, "base")? { Some(b) => expect_int(th, b)?, None => 10 };
            if base != 10 && base != 16 { return Err(th.arg_error(format!("Unsupported integer base: {base}, expected 10 or 16"))); }
            scan_int(th, s, base)
        }),
    ] {
        def(c, n, ar, f);
    }
    def_alias(c, "<<", "concat");
    def_alias(c, "pointer", "pos");
    def_alias(c, "pointer=", "pos=");
    def_alias(c, "bol?", "beginning_of_line?");
    // the strscan gem's lib/strscan/strscan.rb defines scan_integer over these C privates
    def_private(c, "scan_base10_integer", 0, |th, s, _, _| scan_int(th, s, 10));
    def_private(c, "scan_base16_integer", 0, |th, s, _, _| scan_int(th, s, 16));
    Ok(())
}
