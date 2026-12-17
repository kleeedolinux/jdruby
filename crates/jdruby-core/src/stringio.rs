//! StringIO (built in; `require "stringio"` is a no-op feature), Dir.mktmpdir/tmpdir,
//! and a small FileUtils.
use crate::util::*;
use jdruby_gc::Visitor;
use jdruby_runtime::*;

pub struct Sio {
    pub s: Value,
    pub pos: usize,
    pub lineno: i64,
    pub closed_r: bool,
    pub closed_w: bool,
    pub append: bool,
    /// After reopen(other_strio): the StringIO whose state this one shares (strio_copy
    /// shares the struct, so reads/writes on either move the same position).
    pub link: Value,
}
impl Payload for Sio {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.s);
        v.visit_slot(&mut self.link);
    }
}
fn sio_own(v: Value) -> Option<&'static mut Sio> {
    let mut x = typed::<Sio>(v)?;
    for _ in 0..64 {
        if x.link.is_nil() {
            break;
        }
        match typed::<Sio>(x.link) {
            Some(y) => x = y,
            None => break,
        }
    }
    Some(x)
}
static SIO_CLASS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn sio_class() -> Value {
    Value(SIO_CLASS.load(std::sync::atomic::Ordering::Relaxed))
}
fn sio(th: &mut Thread, v: Value) -> R<&'static mut Sio> {
    match sio_own(v) {
        Some(x) => Ok(x),
        None => Err(th.type_error("uninitialized StringIO")),
    }
}
fn sio_r(th: &mut Thread, v: Value) -> R<&'static mut Sio> {
    let x = sio(th, v)?;
    if x.closed_r {
        return Err(th.raise(vm().c.io_error, "not opened for reading"));
    }
    Ok(x)
}
fn sio_w(th: &mut Thread, v: Value) -> R<&'static mut Sio> {
    let x = sio(th, v)?;
    if x.closed_w {
        return Err(th.raise(vm().c.io_error, "not opened for writing"));
    }
    if hdr(x.s).flags & FL_FROZEN != 0 {
        return Err(th.raise(vm().c.io_error, "not modifiable string"));
    }
    Ok(x)
}
fn buf(x: &Sio) -> &'static mut StrBuf {
    &mut rstr(x.s).s
}
fn s_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Io, Box::new(Sio { s: str_from(""), pos: 0, lineno: 0, closed_r: false, closed_w: false, append: false, link: Value::NIL })))
}
fn s_init(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 0, 2)?;
    let st = match a.first() {
        Some(&v) => expect_str(th, v)?,
        // CRuby: String.new with Encoding.default_external
        None => { let s0 = str_from(""); let ec = call(th, vm().c.object, intern("const_get"), &[intern("Encoding")])?; let de = call(th, ec, intern("default_external"), &[])?; call_str(th, s0, "force_encoding", &[de])?; s0 }
    };
    let frozen = hdr(st).flags & FL_FROZEN != 0;
    let pos_mode = a.get(1).copied().filter(|v| !v.is_nil());
    if pos_mode.is_some() && kw_get(th, kw, "mode")?.is_some_and(|v| !v.is_nil()) {
        return Err(th.arg_error("mode specified twice"));
    }
    // rb_io_extract_modeenc: an encoding both in the mode string and as keyword, b and t both
    let pos_s = match pos_mode { Some(v) if !is_integer(v) => Some(expect_string(th, v)?), _ => None };
    let kw_enc = kw_get(th, kw, "encoding")?.or(kw_get(th, kw, "external_encoding")?).is_some_and(|v| !v.is_nil());
    if kw_enc && pos_s.as_deref().is_some_and(|m| m.contains(':')) {
        return Err(th.arg_error("encoding specified twice"));
    }
    let kwb = kw_get(th, kw, "binmode")?.is_some_and(|v| v.truthy());
    let kwt = kw_get(th, kw, "textmode")?.is_some_and(|v| v.truthy());
    if kwb && kwt {
        return Err(th.arg_error("both textmode and binmode specified"));
    }
    let main = pos_s.as_deref().map(|m| m.split(':').next().unwrap_or("").to_string()).unwrap_or_default();
    if (kwb || kwt) && (main.contains('b') || main.contains('t')) {
        return Err(th.arg_error(if kwb && main.contains('b') || kwt && main.contains('t') { "binmode specified twice" } else { "both textmode and binmode specified" }));
    }
    let pos_v = pos_s.as_ref().map(|m| str_from(m.as_str())).or(pos_mode);
    let md = crate::io::mode_arg(th, pos_v, kw, if frozen { "r" } else { "r+" })?;
    if md.w && frozen {
        return Err(crate::exception::raise_errno_code(th, 13, ""));
    }
    let trunc = md.flags & crate::sys::O_TRUNC != 0;
    if trunc {
        check_frozen(th, st)?;
    }
    let x = sio(th, s)?;
    x.s = st;
    wb(s, st);
    x.pos = 0;
    x.lineno = 0;
    x.closed_r = !md.r;
    x.closed_w = !md.w;
    x.append = md.flags & crate::sys::O_APPEND != 0;
    if trunc {
        call_str(th, st, "clear", &[])?;
    }
    // as the reference CRuby 4.0 stringio: an "r:ENC" mode sets external_encoding only (the
    // String keeps its encoding); "b" in the mode string makes it binary; the binmode: and
    // encoding: keywords leave both alone
    ivar_set(th, s, intern("__sio_enc"), Value::NIL)?;
    if let Some(e) = md.ext {
        let ev = crate::string::enc_object(e);
        if pos_s.as_deref().is_some_and(|m| m.contains(':')) {
            ivar_set(th, s, intern("__sio_enc"), ev)?;
        } else if main.contains('b') {
            if frozen { ivar_set(th, s, intern("__sio_enc"), ev)?; } else { call_str(th, st, "force_encoding", &[ev])?; }
        }
    }
    // StringIO#initialize returns self (puma: `class IOBuffer < StringIO; def initialize = super.binmode`)
    Ok(s)
}
fn write_bytes(th: &mut Thread, s: Value, b: &[u8]) -> R<usize> {
    let x = sio_w(th, s)?;
    let v = buf(x);
    if x.append {
        x.pos = v.len();
    }
    if x.pos > v.len() {
        v.resize(x.pos, 0);
    }
    let end = x.pos + b.len();
    if end > v.len() {
        v.resize(end, 0);
    }
    v[x.pos..end].copy_from_slice(b);
    x.pos = end;
    Ok(b.len())
}
fn s_write(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut n = 0;
    for &v in a {
        let st = to_s(th, v)?;
        let b = rstr(st).s.clone();
        n += write_bytes(th, s, &b)?;
    }
    Ok(usz(n))
}
/// Encoding of the lines gets/each_line/readlines return: the external one (strio_getline).
fn line_enc(th: &mut Thread, s: Value) -> R<u64> {
    let e = ivar_get(s, intern("__sio_enc"));
    if e.truthy() {
        return crate::string::enc_from_value(th, e);
    }
    Ok(str_enc(sio(th, s)?.s))
}
fn read_line_str(th: &mut Thread, s: Value, a: &[Value]) -> R<Option<Value>> {
    // (keyword arguments are taken from th.kw first, before any call)
    let Some(l) = read_line(th, s, a)? else { return Ok(None) };
    let enc = line_enc(th, s)?;
    Ok(Some(str_from_vec(l, enc)))
}
fn read_line(th: &mut Thread, s: Value, a: &[Value]) -> R<Option<Vec<u8>>> {
    let (a, kw) = kwargs(th, a);
    let chomp = kw_get(th, kw, "chomp")?.is_some_and(|v| v.truthy());
    let mut sep: Option<Vec<u8>> = Some(b"\n".to_vec());
    let mut limit: Option<usize> = None;
    // prepare_getline_args: (sep), (limit), (sep, limit); one non-String argument is a
    // separator if it converts with #to_str, a limit (#to_int) otherwise
    let mut lim_arg: Option<Value> = None;
    match a.len() {
        0 => {
            // the default separator is $/ (nil: the whole rest)
            let rs = gvar_raw("$/");
            if rs.is_nil() {
                sep = None;
            } else if is_string(rs) && &rstr(rs).s[..] != &b"\n"[..] {
                sep = Some(rstr(rs).s.clone());
            }
        }
        1 => {
            let v = a[0];
            if v.is_nil() {
                sep = None;
            } else if is_string(v) || (!is_integer(v) && respond_to(v, intern("to_str"), true)) {
                sep = Some(rstr(expect_str(th, v)?).s.clone());
            } else {
                lim_arg = Some(v);
            }
        }
        _ => {
            let v = a[0];
            sep = if v.is_nil() { None } else { Some(rstr(expect_str(th, v)?).s.clone()) };
            if !a[1].is_nil() {
                lim_arg = Some(a[1]);
            }
        }
    }
    if let Some(v) = lim_arg {
        // a negative limit means no limit (CRuby)
        let l = expect_int(th, v)?;
        limit = if l < 0 { None } else { Some(l as usize) };
    }
    let enc = if limit.is_some() { line_enc(th, s)? } else { ENC_UTF8 };
    let x = sio_r(th, s)?;
    let v = buf(x);
    if x.pos >= v.len() {
        return Ok(None);
    }
    let rest = &v[x.pos..];
    let para = sep.as_deref() == Some(b"");
    let mut n = match &sep {
        None => rest.len(),
        Some(sp) if para => {
            // paragraph mode: up to and including a run of newlines
            match rest.windows(2).position(|w| w == b"\n\n") {
                Some(i) => {
                    let mut e = i + 2;
                    while e < rest.len() && rest[e] == b'\n' {
                        e += 1;
                    }
                    let _ = sp;
                    e
                }
                None => rest.len(),
            }
        }
        Some(sp) => match rest.windows(sp.len()).position(|w| w == &sp[..]) {
            Some(i) => i + sp.len(),
            None => rest.len(),
        },
    };
    if let Some(l) = limit {
        if l < n {
            // the limit does not split a character: finish the one it falls into
            let mut i = 0;
            while i < l {
                i += crate::string::enc_char_len(enc, rest, i).max(1);
            }
            n = i.min(n);
        }
    }
    let mut line = rest[..n].to_vec();
    x.pos += n;
    x.lineno += 1;
    if chomp {
        if let Some(sp) = &sep {
            if para {
                while line.last() == Some(&b'\n') {
                    line.pop();
                }
            } else if line.ends_with(sp) {
                line.truncate(line.len() - sp.len());
                if sp == b"\n" && line.last() == Some(&b'\r') {
                    line.pop();
                }
            }
        }
    }
    Ok(Some(line))
}
fn s_gets(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let v = read_line_str(th, s, a)?.unwrap_or(Value::NIL);
    set_last_line(th, v);
    Ok(v)
}
fn s_each_line(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_line", a);
    zero_limit(th, a, "each_line")?;
    let kw = th.kw;
    loop {
        th.kw = kw;
        match read_line_str(th, s, a)? {
            Some(l) => {
                yield1(th, b, l)?;
            }
            None => break,
        }
    }
    Ok(s)
}
/// StringIO#each_line/#readlines with a 0 limit raise like CRuby (it would loop forever).
fn zero_limit(th: &mut Thread, a: &[Value], m: &str) -> R<()> {
    if a.iter().any(|v| v.is_fixnum() && v.as_fixnum() == 0) {
        return Err(th.arg_error(format!("invalid limit: 0 for {}", m)));
    }
    Ok(())
}
fn s_readlines(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    zero_limit(th, a, "readlines")?;
    let out = ary_new(vec![]);
    let kw = th.kw;
    loop {
        th.kw = kw;
        match read_line_str(th, s, a)? {
            Some(l) => ary_push(out, l),
            None => break,
        }
    }
    Ok(out)
}
/// read([len[, outbuf]]): with an outbuf the data replaces its contents (emptied at EOF)
/// and the outbuf is returned (activestorage compute_checksum_in_chunks).
fn s_read(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    // the buffer converts with #to_str (TypeError otherwise) before anything is read
    let outbuf = match a.get(1) {
        Some(&o) if !o.is_nil() => Some(expect_str(th, o)?),
        _ => None,
    };
    let r = s_read_new(th, s, &a[..a.len().min(1)], b)?;
    match outbuf {
        Some(o) => {
            check_frozen(th, o)?;
            if r.is_nil() {
                str_replace_bytes(o, &[]);
                return Ok(Value::NIL);
            }
            let bytes = str_bytes(r).to_vec();
            str_replace_bytes(o, &bytes);
            Ok(o)
        }
        _ => Ok(r),
    }
}
fn s_read_new(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let x = sio_r(th, s)?;
    let v = buf(x);
    let start = x.pos.min(v.len());
    match a.first() {
        Some(&n) if !n.is_nil() => {
            let n = expect_int(th, n)?;
            if n < 0 {
                return Err(th.arg_error(format!("negative length {} given", n)));
            }
            let x = sio_r(th, s)?;
            if start >= v.len() && n > 0 {
                return Ok(Value::NIL);
            }
            let e = (start + n as usize).min(v.len());
            x.pos = e;
            Ok(str_from_vec(v[start..e].to_vec(), ENC_BINARY))
        }
        _ => {
            x.pos = v.len();
            Ok(str_from_vec(v[start..].to_vec(), str_enc(x.s)))
        }
    }
}
/// readpartial / read_nonblock / sysread: like read(n) but EOF raises (unless exception: false).
fn s_partial(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    let exc = kw_get(th, kw, "exception")?.is_none_or(|v| v.truthy());
    let outbuf = match a.get(1) {
        Some(&o) if !o.is_nil() => Some(expect_str(th, o)?),
        _ => None,
    };
    let r = s_read(th, s, &a[..a.len().min(1)], b)?;
    if r.is_nil() {
        if !exc {
            return Ok(Value::NIL);
        }
        return Err(th.raise(vm().c.eof_error, "end of file reached"));
    }
    if let Some(o) = outbuf {
        {
            let bytes = str_bytes(r).to_vec();
            str_replace_bytes(o, &bytes);
            return Ok(o);
        }
    }
    Ok(r)
}
fn s_getc(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let x = sio_r(th, s)?;
    let v = buf(x);
    if x.pos >= v.len() {
        return Ok(Value::NIL);
    }
    let n = utf8_len(v[x.pos]).min(v.len() - x.pos);
    let r = v[x.pos..x.pos + n].to_vec();
    x.pos += n;
    Ok(str_from_vec(r, ENC_UTF8))
}
fn s_ungetc(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    if a[0].is_nil() {
        return Ok(Value::NIL);
    }
    let b = if is_integer(a[0]) { vec![expect_int(th, a[0])? as u8] } else { rstr(expect_str(th, a[0])?).s.clone() };
    let x = sio_r(th, s)?;
    let v = buf(x);
    if x.pos > v.len() {
        // ungetc past the end pads with NUL bytes up to the position (CRuby)
        v.resize(x.pos, 0);
    }
    if x.pos >= b.len() && v[x.pos - b.len()..x.pos] == b[..] {
        x.pos -= b.len();
    } else {
        let p = x.pos.min(v.len());
        let mut nv = b.clone();
        nv.extend_from_slice(&v[p..]);
        v.truncate(p.saturating_sub(b.len().min(p)));
        let keep = v.len();
        v.extend_from_slice(&nv);
        x.pos = keep;
    }
    Ok(Value::NIL)
}
fn s_seek(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let off = expect_int(th, a[0])?;
    let whence = if a.len() > 1 { if is_integer(a[1]) { expect_int(th, a[1])? } else { match sym_str(a[1]) { "SET" => 0, "CUR" => 1, "END" => 2, _ => -1 } } } else { 0 };
    let x = sio(th, s)?;
    if x.closed_r && x.closed_w {
        return Err(th.raise(vm().c.io_error, "closed stream"));
    }
    if !(0..=2).contains(&whence) {
        return Err(crate::exception::raise_errno_code(th, 22, "invalid whence"));
    }
    let base = match whence {
        1 => x.pos as i64,
        2 => buf(x).len() as i64,
        _ => 0,
    };
    let p = base + off;
    if p < 0 {
        return Err(crate::exception::raise_errno_code(th, 22, ""));
    }
    x.pos = p as usize;
    Ok(Value::fixnum(0))
}

pub fn init() {
    let c = define_class("StringIO", vm().c.object);
    SIO_CLASS.store(c.0, std::sync::atomic::Ordering::Relaxed);
    include_module(main_thread(), c, vm().c.enumerable).ok();
    cdata(c).alloc = Some(s_alloc);
    def_private(c, "initialize", -1, s_init);
    const_set(c, intern("VERSION"), freeze(str_from("3.2.0")));
    def_s(c, "open", -1, |th, c, a, b| {
        let o = s_alloc(th, c)?;
        let kw = th.kw;
        th.kw = kw;
        s_init(th, o, a, Value::NIL)?;
        if b.truthy() {
            // strio_s_open: the block's value; afterwards (also on an exception) closed and
            // #string is nil (strio_finalize)
            let _g = root_scope();
            let o = root(o);
            let r = yield1(th, b, o);
            if let Some(x) = sio_own(o) {
                x.closed_r = true;
                x.closed_w = true;
            }
            ivar_set(th, o, intern("__sio_fin"), Value::TRUE)?;
            return r;
        }
        Ok(o)
    });
    // StringIO#reopen(other_strio) shares other's buffer and state (CRuby strio_copy);
    // reopen(string = "", mode) re-initializes like StringIO.new
    def(c, "reopen", -1, |th, s, a, _| {
        if a.len() == 1 && !is_string(a[0]) && typed::<Sio>(a[0]).is_some() {
            sio(th, s)?;
            let o = a[0];
            if o != s && !sio_own(o).is_some_and(|t| std::ptr::eq(t, typed::<Sio>(s).unwrap())) {
                typed::<Sio>(s).unwrap().link = o;
                wb(s, o);
            }
            return Ok(s);
        }
        // re-initializes the (possibly shared) state, as CRuby's strio_init on ptr
        s_init(th, s, a, Value::NIL)?;
        Ok(s)
    });
    for (n, ar, f) in [
        ("string", 0, (|th, s, _, _| { let v = sio(th, s)?.s; if ivar_get(s, intern("__sio_fin")).truthy() { return Ok(Value::NIL); } Ok(v) }) as RFn),
        ("string=", 1, |th, s, a, _| { let st = expect_str(th, a[0])?; let x = sio(th, s)?; x.s = st; wb(s, st); x.pos = 0; x.lineno = 0; if ivar_get(s, intern("__sio_fin")).truthy() { ivar_set(th, s, intern("__sio_fin"), Value::NIL)?; } Ok(st) }),
        ("write", -1, s_write),
        ("syswrite", -1, s_write),
        // rb_io_print: no arguments prints $_; the output record separator $\ follows
        ("print", -1, |th, s, a, _| {
            if a.is_empty() {
                let l = last_line(th);
                s_write(th, s, &[l], Value::NIL)?;
            } else {
                s_write(th, s, a, Value::NIL)?;
            }
            let ors = gvar_raw("$\\");
            if ors.truthy() {
                s_write(th, s, &[ors], Value::NIL)?;
            }
            Ok(Value::NIL)
        }),
        ("<<", 1, |th, s, a, _| { s_write(th, s, a, Value::NIL)?; Ok(s) }),
        ("puts", -1, |th, s, a, _| { let b = crate::kernel::puts_bytes(th, a)?; write_bytes(th, s, &b)?; Ok(Value::NIL) }),
        ("printf", -1, |th, s, a, b| { let k = vm().c.kernel; let st = call_blk(th, k, intern("format"), a, b)?; s_write(th, s, &[st], Value::NIL)?; Ok(Value::NIL) }),
        ("putc", 1, |th, s, a, _| { let b = if is_integer(a[0]) { vec![expect_int(th, a[0])? as u8] } else { let st = expect_str(th, a[0])?; rstr(st).s.iter().take(1).copied().collect() }; write_bytes(th, s, &b)?; Ok(a[0]) }),
        ("gets", -1, s_gets),
        ("readline", -1, |th, s, a, b| { let l = s_gets(th, s, a, b)?; if l.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } Ok(l) }),
        ("each_line", -1, s_each_line),
        ("each", -1, s_each_line),
        ("readlines", -1, s_readlines),
        ("read", -1, s_read),
        ("readpartial", -1, s_partial),
        ("read_nonblock", -1, s_partial),
        ("sysread", -1, s_partial),
        ("write_nonblock", -1, |th, s, a, _| { let (a, _kw) = kwargs(th, a); let st = to_s(th, a[0])?; let b = str_bytes(st).to_vec(); write_bytes(th, s, &b)?; Ok(usz(b.len())) }),
        ("pread", 2, |th, s, a, _| { let n = expect_int(th, a[0])? as usize; let off = expect_int(th, a[1])? as usize; let x = sio_r(th, s)?; let v = buf(x); if off >= v.len() && n > 0 { return Err(th.raise(vm().c.eof_error, "end of file reached")); } let e = (off + n).min(v.len()); Ok(str_from_vec(v[off.min(e)..e].to_vec(), ENC_BINARY)) }),
        ("each_byte", 0, |th, s, _, b| { need_block!(th, b, s, "each_byte", &[]); loop { let x = sio_r(th, s)?; let v = buf(x); if x.pos >= v.len() { break; } x.pos += 1; let c = fix(v[x.pos - 1] as i64); yield1(th, b, c)?; } Ok(s) }),
        ("readbyte", 0, |th, s, _, _| { let x = sio_r(th, s)?; let v = buf(x); if x.pos >= v.len() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } x.pos += 1; Ok(fix(v[x.pos - 1] as i64)) }),
        ("getc", 0, s_getc),
        // (io/console's StringIO#getch: one character, as getc)
        ("getch", -1, |th, s, _, b| s_getc(th, s, &[], b)),
        ("each_char", 0, |th, s, _, b| { need_block!(th, b, s, "each_char", &[]); loop { let ch = s_getc(th, s, &[], Value::NIL)?; if ch.is_nil() { break; } yield1(th, b, ch)?; } Ok(s) }),
        ("getbyte", 0, |th, s, _, _| { let x = sio_r(th, s)?; let v = buf(x); if x.pos >= v.len() { return Ok(Value::NIL); } x.pos += 1; Ok(fix(v[x.pos - 1] as i64)) }),
        ("readchar", 0, |th, s, _, _| { let ch = s_getc(th, s, &[], Value::NIL)?; if ch.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } Ok(ch) }),
        ("ungetc", 1, s_ungetc),
        ("eof?", 0, |th, s, _, _| { let x = sio_r(th, s)?; Ok(bool_v(x.pos >= buf(x).len())) }),
        ("eof", 0, |th, s, _, _| { let x = sio_r(th, s)?; Ok(bool_v(x.pos >= buf(x).len())) }),
        ("pos", 0, |th, s, _, _| Ok(usz(sio(th, s)?.pos))),
        ("tell", 0, |th, s, _, _| Ok(usz(sio(th, s)?.pos))),
        ("pos=", 1, |th, s, a, _| { let p = expect_int(th, a[0])?; if p < 0 { return Err(crate::exception::raise_errno_code(th, 22, "")); } sio(th, s)?.pos = p as usize; Ok(a[0]) }),
        ("seek", -1, s_seek),
        ("rewind", 0, |th, s, _, _| { let x = sio(th, s)?; x.pos = 0; x.lineno = 0; Ok(Value::fixnum(0)) }),
        ("lineno", 0, |th, s, _, _| Ok(fix(sio(th, s)?.lineno))),
        ("lineno=", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; sio(th, s)?.lineno = n; Ok(a[0]) }),
        ("size", 0, |th, s, _, _| Ok(usz(buf(sio(th, s)?).len()))),
        ("length", 0, |th, s, _, _| Ok(usz(buf(sio(th, s)?).len()))),
        ("truncate", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; if n < 0 { return Err(crate::exception::raise_errno_code(th, 22, "negative length")); } let x = sio_w(th, s)?; buf(x).resize(n.max(0) as usize, 0); Ok(Value::fixnum(0)) }),
        ("close", 0, |th, s, _, _| { let x = sio(th, s)?; x.closed_r = true; x.closed_w = true; Ok(Value::NIL) }),
        ("close_read", 0, |th, s, _, _| { sio(th, s)?.closed_r = true; Ok(Value::NIL) }),
        ("close_write", 0, |th, s, _, _| { sio(th, s)?.closed_w = true; Ok(Value::NIL) }),
        ("closed?", 0, |th, s, _, _| { let x = sio(th, s)?; Ok(bool_v(x.closed_r && x.closed_w)) }),
        ("closed_read?", 0, |th, s, _, _| Ok(bool_v(sio(th, s)?.closed_r))),
        ("closed_write?", 0, |th, s, _, _| Ok(bool_v(sio(th, s)?.closed_w))),
        ("sync", 0, |_, _, _, _| Ok(Value::TRUE)),
        ("sync=", 1, |_, _, a, _| Ok(a[0])),
        ("flush", 0, |_, s, _, _| Ok(s)),
        ("fsync", 0, |_, _, _, _| Ok(Value::fixnum(0))),
        ("fileno", 0, |_, _, _, _| Ok(Value::NIL)),
        ("tty?", 0, |_, _, _, _| Ok(Value::FALSE)),
        ("isatty", 0, |_, _, _, _| Ok(Value::FALSE)),
        // The external encoding is the underlying String's (CRuby keeps a separate one
        // only for frozen strings); rack.input must report ASCII-8BIT (Rack::Lint).
        ("binmode", 0, |th, s, _, _| {
            let st = sio(th, s)?.s;
            if hdr(st).flags & FL_FROZEN == 0 { call_str(th, st, "force_encoding", &[str_from("ASCII-8BIT")])?; } else {
                let enc = call(th, vm().c.object, intern("const_get"), &[intern("Encoding")])?;
                let b = call(th, enc, intern("find"), &[str_from("ASCII-8BIT")])?;
                ivar_set(th, s, intern("__sio_enc"), b)?;
            }
            Ok(s)
        }),
        ("set_encoding", -1, |th, s, a, _| {
            let st = sio(th, s)?.s;
            let e = match a.first() { Some(&e) if !e.is_nil() => e, _ => { let ec = call(th, vm().c.object, intern("const_get"), &[intern("Encoding")])?; call(th, ec, intern("default_external"), &[])? } };
            let e = if is_string(e) { str_from(str_lossy(e).split(':').next().unwrap_or("").to_string()) } else { e };
            if hdr(st).flags & FL_FROZEN == 0 {
                call_str(th, st, "force_encoding", &[e])?;
                ivar_set(th, s, intern("__sio_enc"), Value::NIL)?;
            } else {
                // frozen source (Rack::MockRequest input literal): keep the encoding aside
                let enc = call(th, vm().c.object, intern("const_get"), &[intern("Encoding")])?;
                let e = if is_string(e) { call(th, enc, intern("find"), &[e])? } else { e };
                ivar_set(th, s, intern("__sio_enc"), e)?;
            }
            Ok(s)
        }),
        ("external_encoding", 0, |th, s, _, _| {
            let st = sio(th, s)?.s;
            let e = ivar_get(s, intern("__sio_enc"));
            if e.truthy() { return Ok(e); }
            call(th, st, intern("encoding"), &[])
        }),
        ("internal_encoding", 0, |_, _, _, _| Ok(Value::NIL)),
        ("pid", 0, |_, _, _, _| Ok(Value::NIL)),
        ("ungetbyte", 1, |th, s, a, b| {
            let v = if is_integer(a[0]) { fix(expect_int(th, a[0])? & 0xff) } else { a[0] };
            s_ungetc(th, s, &[v], b)
        }),
        ("each_codepoint", 0, |th, s, _, b| {
            need_block!(th, b, s, "each_codepoint", &[]);
            loop {
                let ch = s_getc(th, s, &[], Value::NIL)?;
                if ch.is_nil() {
                    break;
                }
                let cp = call_str(th, ch, "ord", &[])?;
                yield1(th, b, cp)?;
            }
            Ok(s)
        }),
        // a BOM at the start selects the encoding and is skipped (CRuby strio_set_encoding_by_bom)
        ("set_encoding_by_bom", 0, |th, s, _, _| {
            let x = sio(th, s)?;
            let v = buf(x).clone();
            let boms: [(&[u8], &str); 5] = [(b"\xEF\xBB\xBF", "UTF-8"), (b"\x00\x00\xFE\xFF", "UTF-32BE"), (b"\xFF\xFE\x00\x00", "UTF-32LE"), (b"\xFE\xFF", "UTF-16BE"), (b"\xFF\xFE", "UTF-16LE")];
            for (bom, name) in boms {
                if v.starts_with(bom) {
                    sio(th, s)?.pos = bom.len();
                    let ec = call(th, vm().c.object, intern("const_get"), &[intern("Encoding")])?;
                    let e = call(th, ec, intern("find"), &[str_from(name)])?;
                    call_str(th, s, "set_encoding", &[e])?;
                    return Ok(e);
                }
            }
            Ok(Value::NIL)
        }),
    ] {
        def(c, n, ar, f);
    }
    vm().builtin_features.insert("stringio".into(), |_| Ok(()));
    // tmpdir
    let dc = vm().c.dir;
    def_s(dc, "tmpdir", 0, |_, _, _, _| Ok(str_from(tmpdir())));
    def_s(dc, "mktmpdir", -1, mktmpdir);
    // the real tmpdir.rb / fileutils.rb load from the stdlib; these are fallbacks
    // FileUtils
    let fu = define_module("FileUtils");
    for (n, ar, f) in [
        ("mkdir_p", -1, (|th, _, a, _| fu_each(th, a[0], |p| std::fs::create_dir_all(p))) as RFn),
        ("makedirs", -1, |th, _, a, _| fu_each(th, a[0], |p| std::fs::create_dir_all(p))),
        ("mkdir", -1, |th, _, a, _| fu_each(th, a[0], |p| std::fs::create_dir(p))),
        ("rm", -1, |th, _, a, _| fu_each(th, a[0], |p| std::fs::remove_file(p))),
        ("rm_f", -1, |th, _, a, _| fu_each(th, a[0], |p| { let _ = std::fs::remove_file(p); Ok(()) })),
        ("rm_r", -1, |th, _, a, _| fu_each(th, a[0], rm_rf_path)),
        ("rm_rf", -1, |th, _, a, _| fu_each(th, a[0], |p| { let _ = rm_rf_path(p); Ok(()) })),
        ("remove_entry", -1, |th, _, a, _| fu_each(th, a[0], rm_rf_path)),
        ("rmdir", -1, |th, _, a, _| fu_each(th, a[0], |p| std::fs::remove_dir(p))),
        ("touch", -1, |th, _, a, _| fu_each(th, a[0], |p| std::fs::OpenOptions::new().create(true).append(true).open(p).map(|_| ()))),
        ("cp", -1, |th, _, a, _| { let (x, y) = (expect_string(th, a[0])?, expect_string(th, a[1])?); let y = if std::path::Path::new(&y).is_dir() { format!("{}/{}", y, x.rsplit('/').next().unwrap_or(&x)) } else { y }; std::fs::copy(&x, &y).map_err(|e| crate::exception::raise_errno(th, &e, &x))?; Ok(Value::NIL) }),
        ("mv", -1, |th, _, a, _| { let (x, y) = (expect_string(th, a[0])?, expect_string(th, a[1])?); let y = if std::path::Path::new(&y).is_dir() { format!("{}/{}", y, x.rsplit('/').next().unwrap_or(&x)) } else { y }; std::fs::rename(&x, &y).map_err(|e| crate::exception::raise_errno(th, &e, &x))?; Ok(Value::fixnum(0)) }),
        ("pwd", 0, |_, _, _, _| Ok(str_from(std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()))),
    ] {
        def_mf(fu, n, ar, f);
    }

}
fn rm_rf_path(p: &str) -> std::io::Result<()> {
    let path = std::path::Path::new(p);
    if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}
fn fu_each(th: &mut Thread, v: Value, f: fn(&str) -> std::io::Result<()>) -> R {
    let list: Vec<Value> = if is_array(v) { ary(v).clone() } else { vec![v] };
    for x in &list {
        let p = expect_string(th, *x)?;
        if let Err(e) = f(&p) {
            return Err(crate::exception::raise_errno(th, &e, &p));
        }
    }
    Ok(if is_array(v) { v } else { ary_new(list) })
}
fn tmpdir() -> String {
    std::env::var("TMPDIR").ok().filter(|d| !d.is_empty() && std::path::Path::new(d).is_dir()).unwrap_or_else(|| "/tmp".into()).trim_end_matches('/').to_string()
}
static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn mktmpdir(th: &mut Thread, _c: Value, a: &[Value], b: Value) -> R {
    let (a, _) = kwargs(th, a);
    let (prefix, suffix) = match a.first() {
        Some(&v) if is_array(v) => (ary(v).first().map(|x| str_lossy(*x)).unwrap_or_default(), ary(v).get(1).map(|x| str_lossy(*x)).unwrap_or_default()),
        Some(&v) if !v.is_nil() => (expect_string(th, v)?, String::new()),
        _ => ("d".to_string(), String::new()),
    };
    let base = if a.len() > 1 && !a[1].is_nil() { expect_string(th, a[1])? } else { tmpdir() };
    let pid = std::process::id();
    let path = loop {
        let n = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let p = format!("{}/{}{}-{}-{:x}{}", base, prefix, chrono_day(), pid, (t as u64 ^ (n * 0x9e37_79b9)) & 0xffffff, suffix);
        match std::fs::create_dir(&p) {
            Ok(()) => break p,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(crate::exception::raise_errno(th, &e, &p)),
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
    }
    if b.is_nil() {
        return Ok(str_from(path));
    }
    let r = yield1(th, b, str_from(&path));
    let _ = std::fs::remove_dir_all(&path);
    r
}
fn chrono_day() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}{:02}{:02}", y, m, d)
}
