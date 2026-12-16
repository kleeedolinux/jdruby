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
impl Payload for Scan {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(Scan { pos: self.pos, prev: self.prev, regs: self.regs.clone(), names: self.names.clone(), fixed: self.fixed }))
    }
}
fn sc(v: Value) -> &'static mut Scan {
    typed::<Scan>(v).expect("StringScanner")
}
fn sstr(s: Value) -> Value {
    ivar_get(s, intern("__str"))
}
fn sub(s: Value, a: usize, b: usize) -> Value {
    let st = sstr(s);
    let bytes = str_bytes(st);
    let (a, b) = (a.min(bytes.len()), b.min(bytes.len()));
    str_new_class(&bytes[a..b.max(a)], str_enc(st), vm().c.string)
}
fn err_class() -> Value {
    let c = const_get_own(vm().c.object, intern("StringScanner")).unwrap();
    const_get_own(c, intern("Error")).unwrap()
}
fn scan_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Struct, Box::new(Scan { pos: 0, prev: 0, regs: None, names: vec![], fixed: false })))
}
fn s_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let st = expect_str(th, a[0])?;
    ivar_set_raw(s, intern("__str"), st);
    let x = sc(s);
    x.pos = 0;
    x.prev = 0;
    x.regs = None;
    x.fixed = kw_get(th, kw, "fixed_anchor")?.is_some_and(|v| v.truthy());
    Ok(Value::NIL)
}
/// Core of scan/skip/match?/check/scan_until/...: `head` = anchored at the pointer.
fn do_scan(th: &mut Thread, s: Value, pat: Value, advance: bool, ret_str: bool, head: bool) -> R {
    let st = sstr(s);
    if !is_string(st) {
        return Err(th.arg_error("uninitialized StringScanner object"));
    }
    let bytes = str_bytes(st).to_vec();
    let x = sc(s);
    if x.pos > bytes.len() {
        x.regs = None;
        return Ok(Value::NIL);
    }
    let rest = &bytes[x.pos..];
    let found: Option<(Vec<Option<(usize, usize)>>, Vec<(String, usize)>)> = if crate::regexp::is_regexp(pat) {
        if x.fixed {
            // fixed anchor: match against the whole string at the pointer
            let r = crate::regexp::re_match_at(th, pat, st, x.pos)?;
            if head {
                r.map(|m| (crate::regexp::md_regs(m).to_vec(), crate::regexp::md_names(m)))
                    .map(|(regs, n)| (regs.into_iter().map(|g| g.map(|(a, b)| (a - x.pos, b - x.pos))).collect(), n))
            } else {
                crate::regexp::re_search(th, pat, st, x.pos, false)?.map(|m| (crate::regexp::md_regs(m).to_vec(), crate::regexp::md_names(m))).map(|(regs, n)| (regs.into_iter().map(|g| g.map(|(a, b)| (a - x.pos, b - x.pos))).collect(), n))
            }
        } else {
            crate::regexp::re_regs(pat, rest, head)
        }
    } else {
        let p = expect_str(th, pat)?;
        let pb = str_bytes(p).to_vec();
        if head {
            if rest.starts_with(&pb) { Some((vec![Some((0, pb.len()))], vec![])) } else { None }
        } else {
            let at = if pb.is_empty() { Some(0) } else { rest.windows(pb.len()).position(|w| w == pb.as_slice()) };
            at.map(|i| (vec![Some((i, i + pb.len()))], vec![]))
        }
    };
    let x = sc(s);
    match found {
        None => {
            x.regs = None;
            Ok(Value::NIL)
        }
        Some((regs, names)) => {
            let base = x.pos;
            let end = regs[0].map(|r| r.1).unwrap_or(0);
            x.regs = Some(regs.into_iter().map(|g| g.map(|(a, b)| (a + base, b + base))).collect());
            x.names = names;
            x.prev = base;
            if advance {
                x.pos = base + end;
            }
            if ret_str {
                Ok(sub(s, base, base + end))
            } else {
                Ok(usz(end))
            }
        }
    }
}
fn group_index(th: &mut Thread, s: Value, k: Value) -> R<Option<usize>> {
    let x = sc(s);
    if is_integer(k) {
        let n = expect_int(th, k)?;
        let len = x.regs.as_ref().map_or(0, |r| r.len()) as i64;
        let i = if n < 0 { n + len } else { n };
        return Ok(if i < 0 || i >= len { None } else { Some(i as usize) });
    }
    let name = if k.is_static_sym() { sym_str(k).to_string() } else { expect_string(th, k)? };
    match x.names.iter().rev().find(|(n, _)| *n == name) {
        Some((_, i)) => Ok(Some(*i)),
        None => Err(th.raise(vm().c.index_error, format!("undefined group name reference: {}", name))),
    }
}
fn s_aref(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if sc(s).regs.is_none() {
        return Ok(Value::NIL);
    }
    let Some(i) = group_index(th, s, a[0])? else { return Ok(Value::NIL) };
    let Some(&g) = sc(s).regs.as_ref().unwrap().get(i) else { return Ok(Value::NIL) };
    Ok(match g {
        Some((p, q)) => sub(s, p, q),
        None => Value::NIL,
    })
}
fn s_inspect(_th: &mut Thread, s: Value) -> R {
    let st = sstr(s);
    if !is_string(st) {
        return Ok(str_from("#<StringScanner (uninitialized)>"));
    }
    let b = str_bytes(st).to_vec();
    let pos = sc(s).pos;
    if pos >= b.len() {
        return Ok(str_from(format!("#<StringScanner {}/{} @ fin>", pos, b.len())));
    }
    let q = |v: &[u8]| str_inspect_bytes(v, str_enc(st));
    let mut out = format!("#<StringScanner {}/{}", pos, b.len());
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
    let src = if base == 16 { "[+-]?(?:0x)?[0-9a-fA-F]+" } else { "[+-]?\\d+" };
    let re = crate::regexp::regexp_new(th, src.as_bytes(), 0)?;
    let m = do_scan(th, s, re, true, true, true)?;
    if m.is_nil() {
        return Ok(Value::NIL);
    }
    call_str(th, m, "to_i", &[fix(base)])
}
pub fn init() {
    vm().builtin_features.insert("strscan.so".into(), |_| {
        define();
        Ok(())
    });
}
fn _unused(_th: &mut Thread) -> R<()> {
    Ok(())
}
fn define() {
    let c = define_class("StringScanner", vm().c.object);
    cdata(c).alloc = Some(scan_alloc);
    define_class_under(c, "Error", vm().c.standard_error);
    const_set(c, intern("Version"), freeze(str_from("3.1.6")));
    const_set(c, intern("Id"), freeze(str_from("$Id$")));
    def_private(c, "initialize", -1, s_init);
    def(c, "initialize_copy", 1, |_, s, a, _| { let o = sc(a[0]); let n = Scan { pos: o.pos, prev: o.prev, regs: o.regs.clone(), names: o.names.clone(), fixed: o.fixed }; *sc(s) = n; ivar_set_raw(s, intern("__str"), sstr(a[0])); Ok(s) });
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
        ("getch", 0, |_, s, _, _| {
            let st = sstr(s);
            let b = str_bytes(st);
            let x = sc(s);
            if x.pos >= b.len() { x.regs = None; return Ok(Value::NIL); }
            let n = if str_enc(st) == ENC_BINARY { 1 } else { utf8_len(b[x.pos]).min(b.len() - x.pos).max(1) };
            let p = x.pos;
            x.prev = p;
            x.pos += n;
            x.regs = Some(vec![Some((p, p + n))]);
            x.names.clear();
            Ok(sub(s, p, p + n))
        }),
        ("get_byte", 0, |_, s, _, _| {
            let b = str_bytes(sstr(s));
            let x = sc(s);
            if x.pos >= b.len() { x.regs = None; return Ok(Value::NIL); }
            let p = x.pos;
            x.prev = p;
            x.pos += 1;
            x.regs = Some(vec![Some((p, p + 1))]);
            x.names.clear();
            Ok(sub(s, p, p + 1))
        }),
        ("scan_byte", 0, |_, s, _, _| {
            let b = str_bytes(sstr(s));
            let x = sc(s);
            if x.pos >= b.len() { x.regs = None; return Ok(Value::NIL); }
            let p = x.pos;
            let v = b[p];
            x.prev = p;
            x.pos += 1;
            x.regs = Some(vec![Some((p, p + 1))]);
            Ok(fix(v as i64))
        }),
        ("peek_byte", 0, |_, s, _, _| { let b = str_bytes(sstr(s)); let p = sc(s).pos; Ok(if p < b.len() { fix(b[p] as i64) } else { Value::NIL }) }),
        ("peek", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; if n < 0 { return Err(th.arg_error("negative string size (or size too big)")); } let p = sc(s).pos; Ok(sub(s, p, p + n as usize)) }),
        ("peep", 1, |th, s, a, _| { let n = expect_int(th, a[0])? as usize; let p = sc(s).pos; Ok(sub(s, p, p + n)) }),
        ("rest", 0, |_, s, _, _| { let n = str_bytes(sstr(s)).len(); let p = sc(s).pos; Ok(sub(s, p, n)) }),
        ("rest?", 0, |_, s, _, _| Ok(bool_v(sc(s).pos < str_bytes(sstr(s)).len()))),
        ("rest_size", 0, |_, s, _, _| Ok(usz(str_bytes(sstr(s)).len().saturating_sub(sc(s).pos)))),
        ("eos?", 0, |_, s, _, _| Ok(bool_v(sc(s).pos >= str_bytes(sstr(s)).len()))),
        ("empty?", 0, |_, s, _, _| Ok(bool_v(sc(s).pos >= str_bytes(sstr(s)).len()))),
        ("beginning_of_line?", 0, |_, s, _, _| { let p = sc(s).pos; let b = str_bytes(sstr(s)); Ok(bool_v(p == 0 || b.get(p - 1) == Some(&b'\n'))) }),
        ("bol?", 0, |_, s, _, _| { let p = sc(s).pos; let b = str_bytes(sstr(s)); Ok(bool_v(p == 0 || b.get(p - 1) == Some(&b'\n'))) }),
        ("pos", 0, |_, s, _, _| Ok(usz(sc(s).pos))),
        ("pointer", 0, |_, s, _, _| Ok(usz(sc(s).pos))),
        ("pos=", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; let len = str_bytes(sstr(s)).len() as i64; let p = if n < 0 { n + len } else { n }; if p < 0 || p > len { return Err(th.raise(vm().c.range_error, "index out of range")); } sc(s).pos = p as usize; Ok(fix(p)) }),
        ("pointer=", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; let len = str_bytes(sstr(s)).len() as i64; let p = if n < 0 { n + len } else { n }; if p < 0 || p > len { return Err(th.raise(vm().c.range_error, "index out of range")); } sc(s).pos = p as usize; Ok(fix(p)) }),
        ("charpos", 0, |_, s, _, _| { let b = str_bytes(sstr(s)); let p = sc(s).pos.min(b.len()); Ok(usz(String::from_utf8_lossy(&b[..p]).chars().count())) }),
        ("reset", 0, |_, s, _, _| { let x = sc(s); x.pos = 0; x.regs = None; Ok(s) }),
        ("terminate", 0, |_, s, _, _| { let n = str_bytes(sstr(s)).len(); let x = sc(s); x.pos = n; x.regs = None; Ok(s) }),
        ("clear", 0, |_, s, _, _| { let n = str_bytes(sstr(s)).len(); let x = sc(s); x.pos = n; x.regs = None; Ok(s) }),
        ("unscan", 0, |th, s, _, _| { let x = sc(s); if x.regs.is_none() { return Err(th.raise(err_class(), "unscan error: not scanned yet")); } x.pos = x.prev; x.regs = None; Ok(s) }),
        ("matched?", 0, |_, s, _, _| Ok(bool_v(sc(s).regs.is_some()))),
        ("matched", 0, |_, s, _, _| Ok(match &sc(s).regs { Some(r) => { let (a, b) = r[0].unwrap(); sub(s, a, b) } None => Value::NIL })),
        ("matched_size", 0, |_, s, _, _| Ok(match &sc(s).regs { Some(r) => { let (a, b) = r[0].unwrap(); usz(b - a) } None => Value::NIL })),
        ("pre_match", 0, |_, s, _, _| Ok(match &sc(s).regs { Some(r) => { let (a, _) = r[0].unwrap(); sub(s, 0, a) } None => Value::NIL })),
        ("post_match", 0, |_, s, _, _| Ok(match &sc(s).regs { Some(r) => { let (_, b) = r[0].unwrap(); let n = str_bytes(sstr(s)).len(); sub(s, b, n) } None => Value::NIL })),
        ("[]", 1, s_aref),
        ("size", 0, |_, s, _, _| Ok(sc(s).regs.as_ref().map_or(Value::NIL, |r| usz(r.len())))),
        ("captures", 0, |_, s, _, _| { let Some(r) = sc(s).regs.clone() else { return Ok(Value::NIL) }; Ok(ary_collect(r[1..].iter().map(|g| match g { Some((a, b)) => sub(s, *a, *b), None => Value::NIL }))) }),
        ("values_at", -1, |th, s, a, _| { if sc(s).regs.is_none() { return Ok(Value::NIL); } let out = ary_new(vec![]); for &k in a { let v = s_aref(th, s, &[k], Value::NIL)?; ary_push(out, v); } Ok(out) }),
        ("named_captures", 0, |th, s, _, _| { let h = hash_new(); let x = sc(s); let names = x.names.clone(); let regs = x.regs.clone(); for (n, i) in names { let v = match regs.as_ref().and_then(|r| r.get(i).copied().flatten()) { Some((a, b)) => sub(s, a, b), None => Value::NIL }; hash_set(th, h, str_from(&n), v)?; } Ok(h) }),
        ("string", 0, |_, s, _, _| Ok(sstr(s))),
        ("string=", 1, |th, s, a, _| { let st = expect_str(th, a[0])?; ivar_set_raw(s, intern("__str"), st); let x = sc(s); x.pos = 0; x.regs = None; Ok(a[0]) }),
        ("concat", 1, |th, s, a, _| { let st = sstr(s); call_str(th, st, "concat", &[a[0]])?; Ok(s) }),
        ("<<", 1, |th, s, a, _| { let st = sstr(s); call_str(th, st, "concat", &[a[0]])?; Ok(s) }),
        ("fixed_anchor?", 0, |_, s, _, _| Ok(bool_v(sc(s).fixed))),
        ("inspect", 0, |th, s, _, _| s_inspect(th, s)),
        ("scan_integer", -1, |th, s, a, _| {
            let (_a, kw) = kwargs(th, a);
            let base = match kw_get(th, kw, "base")? { Some(b) => expect_int(th, b)?, None => 10 };
            if base != 10 && base != 16 { return Err(th.arg_error(format!("Unsupported integer base: {base}, expected 10 or 16"))); }
            scan_int(th, s, base)
        }),
    ] {
        def(c, n, ar, f);
    }
    // the strscan gem's lib/strscan/strscan.rb defines scan_integer over these C privates
    def_private(c, "scan_base10_integer", 0, |th, s, _, _| scan_int(th, s, 10));
    def_private(c, "scan_base16_integer", 0, |th, s, _, _| scan_int(th, s, 16));

}
