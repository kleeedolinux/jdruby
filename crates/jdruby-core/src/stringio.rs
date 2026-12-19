//! StringIO (built in; `require "stringio"` is a no-op feature), Dir.mktmpdir/tmpdir,
//! and a small FileUtils.
use crate::util::*;
use crate::io::FilePath;
use jdruby_gc::Visitor;
use jdruby_runtime::*;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// A duplicate/reopened StringIO shares the position, string and mode, but
/// closing a handle affects only that handle. Store the shared fields in a
/// single GC object so the collector visits their slots exactly once.
#[derive(Clone, Copy)]
struct Handle {
    data: Value,
    read: bool,
    write: bool,
}
impl Payload for Handle {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.data);
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::new(*self))
    }
}

struct Sio {
    s: Value, // nil is a null device (StringIO.new(nil))
    pos: usize,
    lineno: i64,
    readable: bool,
    writable: bool,
    append: bool,
    enc: Option<u64>,
}
impl Payload for Sio {
    fn trace(&mut self, v: &mut Visitor) {
        v.visit_slot(&mut self.s);
    }
}
impl Sio {
    fn encoding(&self) -> Option<u64> {
        self.enc.or_else(|| (!self.s.is_nil()).then(|| str_enc(self.s)))
    }
    fn bytes(&self) -> &[u8] {
        if self.s.is_nil() { &[] } else { str_bytes(self.s).as_slice() }
    }
}
fn handle(th: &mut Thread, v: Value) -> R<&'static mut Handle> {
    check_frozen(th, v)?;
    typed::<Handle>(v).ok_or_else(|| th.type_error("uninitialized StringIO"))
}
fn stream(th: &mut Thread, s: Value) -> R<(Handle, &'static mut Sio)> {
    let h = *handle(th, s)?;
    let x = typed::<Sio>(h.data).ok_or_else(|| th.raise(vm().c.io_error, "uninitialized stream"))?;
    Ok((h, x))
}
fn sio(th: &mut Thread, s: Value) -> R<&'static mut Sio> {
    Ok(stream(th, s)?.1)
}
fn sio_r(th: &mut Thread, s: Value) -> R<&'static mut Sio> {
    let (h, x) = stream(th, s)?;
    if !h.read || !x.readable {
        return Err(th.raise(vm().c.io_error, "not opened for reading"));
    }
    Ok(x)
}
fn sio_w(th: &mut Thread, s: Value) -> R<&'static mut Sio> {
    let (h, x) = stream(th, s)?;
    if !h.write || !x.writable {
        return Err(th.raise(vm().c.io_error, "not opened for writing"));
    }
    Ok(x)
}
fn modifiable(th: &mut Thread, st: Value) -> R<()> {
    if st.is_nil() { return Ok(()); }
    if is_frozen(st) {
        return Err(th.raise(vm().c.io_error, "not modifiable string"));
    }
    crate::string::modify(th, st)
}
fn s_alloc(_th: &mut Thread, c: Value) -> R {
    Ok(typed_new(c, Kind::Io, Box::new(Handle { data: Value::NIL, read: false, write: false })))
}
fn default_encoding() -> u64 {
    crate::string::DEF_EXT.load(std::sync::atomic::Ordering::Relaxed)
}
fn s_init(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 0, 2)?;
    check_frozen(th, s)?;
    let _g = root_scope();
    let st = root(match a.first() {
        Some(v) if v.is_nil() => Value::NIL,
        Some(&v) => expect_str(th, v)?,
        None => str_from_vec(Vec::new(), default_encoding()),
    });
    let default = if !st.is_nil() && is_frozen(st) { "r" } else { "r+" };
    let md = crate::io::mode_arg(th, a.get(1).copied(), kw, default)?;
    if !st.is_nil() {
        if md.w && is_frozen(st) {
            return Err(crate::exception::raise_errno_code(th, libc::EACCES, ""));
        }
        if md.flags & crate::sys::O_TRUNC != 0 {
            crate::string::modify(th, st)?;
            str_replace_bytes(st, &[]);
        }
    }
    let enc = if a.len() == 1 && !st.is_nil() {
        Some(str_enc(st))
    } else {
        let (ext, int) = crate::io::ext_int_to_encs(md.ext, md.int_);
        int.or(ext)
    };
    let state = Sio {
        s: st, pos: 0, lineno: 0, readable: md.r, writable: md.w,
        append: md.flags & crate::sys::O_APPEND != 0, enc,
    };
    let h = handle(th, s)?;
    if let Some(current) = typed::<Sio>(h.data) {
        *current = state;
        wb(h.data, st);
    } else {
        h.data = typed_new(vm().c.object, Kind::Data, Box::new(state));
        wb(s, h.data);
    }
    h.read |= md.r;
    h.write |= md.w;
    if md.bom {
        set_bom(th, s)?;
    }
    Ok(s)
}
fn s_copy(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    let other = if typed::<Handle>(a[0]).is_some() {
        a[0]
    } else {
        call_opt(th, a[0], intern("to_strio"), &[])?
            .filter(|&o| typed::<Handle>(o).is_some())
            .ok_or_else(|| raise_conv(th, a[0], "StringIO"))?
    };
    if s != other {
        let h = stream(th, other)?.0;
        *handle(th, s)? = h;
        wb(s, h.data);
    }
    Ok(s)
}
fn set_bom(th: &mut Thread, s: Value) -> R {
    let x = sio(th, s)?;
    let (len, enc) = crate::io::detect_bom(x.bytes());
    x.enc = enc;
    if let Some(e) = enc {
        x.pos = len;
        if x.writable && str_enc(x.s) != e {
            check_frozen(th, x.s)?;
            crate::string::force_enc(x.s, e);
        }
        return Ok(crate::string::enc_object(e));
    }
    Ok(Value::NIL)
}
fn set_enc(th: &mut Thread, s: Value, enc: u64, binary: bool) -> R {
    use jdruby_runtime::entry::{FL_CHILLED, FL_CHILLED_SYM};
    let (h, x) = stream(th, s)?;
    x.enc = Some(enc);
    if h.write && x.writable && !x.s.is_nil() && str_enc(x.s) != enc &&
        (binary || hdr(x.s).flags & (FL_CHILLED | FL_CHILLED_SYM) == 0) {
        check_frozen(th, x.s)?;
        crate::string::force_enc(x.s, enc);
    }
    Ok(s)
}
fn s_set_encoding(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    let (a, _) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let enc = if a[0].is_nil() {
        default_encoding()
    } else if is_string(a[0]) {
        let name = str_lossy(a[0]);
        crate::string::enc_from_value(th, str_from(name.split(':').next().unwrap_or_default()))?
    } else {
        crate::string::enc_from_value(th, a[0])?
    };
    set_enc(th, s, enc, false)
}
/// StringIO allows seeks up to LONG_MAX. GcVec's capacity is a u32; check
/// before growing and avoid wrapping its geometric growth at the upper bound.
fn resize(th: &mut Thread, st: Value, size: usize) -> R<()> {
    if size >= u32::MAX as usize {
        return Err(th.arg_error("string size too big"));
    }
    let v = str_bytes(st);
    if size > v.len() && v.capacity() > (u32::MAX as usize / 2) {
        v.reserve_exact(size - v.len());
    }
    v.resize(size, 0);
    Ok(())
}
/// Like rb_str_conv_enc, keep unconvertible bytes when falling back to a
/// binary string. For writes from text incompatible with the stream, report
/// the same compatibility error as a string append.
fn convert(th: &mut Thread, st: Value, enc: u64, write: bool) -> R<(Vec<u8>, u64)> {
    let src = str_enc(st);
    let bytes = str_bytes(st).to_vec();
    if src == enc || enc == ENC_BINARY || (write && enc == ENC_ASCII) ||
        (src == ENC_BINARY && !bytes.is_ascii()) {
        return Ok((bytes, src));
    }
    match crate::string::transcode(th, &bytes, src, enc, None) {
        Ok(bytes) => Ok((bytes, enc)),
        Err(_) if is_a(th.pending(), vm().c.encoding_error) => {
            th.clear_pending();
            if write && !matches!(src, ENC_BINARY | ENC_ASCII) {
                return Err(crate::string::compat_error(th, enc, src));
            }
            Ok((bytes, src))
        }
        Err(e) => Err(e),
    }
}
fn write_string(th: &mut Thread, s: Value, st: Value) -> R<usize> {
    let x = sio_w(th, s)?;
    if x.s.is_nil() { return Ok(0); }
    let enc = x.encoding().unwrap_or(ENC_BINARY);
    let src = str_enc(st);
    let (bytes, converted) = convert(th, st, enc, true)?;
    if bytes.is_empty() { return Ok(0); }
    let backing = sio_w(th, s)?.s;
    modifiable(th, backing)?;
    let x = sio_w(th, s)?;
    if x.s != backing || is_frozen(backing) {
        return Err(th.raise(vm().c.io_error, "not modifiable string"));
    }
    let len = x.bytes().len();
    let start = if x.append { len } else { x.pos };
    let end = start + bytes.len();
    if start == len {
        let dst = str_enc(backing);
        let add = if enc == ENC_BINARY || src == ENC_BINARY { enc } else { converted };
        let new_enc = crate::string::enc_compat_bytes(dst, x.bytes(), add, &bytes)
            .ok_or_else(|| crate::string::compat_error(th, dst, add))?;
        if new_enc != dst { crate::string::force_enc(backing, new_enc); }
    }
    if end > len { resize(th, backing, end)?; }
    str_bytes(backing)[start..end].copy_from_slice(&bytes);
    x.pos = end;
    Ok(bytes.len())
}
fn s_write(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let mut n = 0;
    for &v in a {
        let _g = root_scope();
        sio_w(th, s)?;
        let st = root(to_s(th, v)?);
        n += write_string(th, s, st)?;
    }
    Ok(usz(n))
}
fn line_options(th: &mut Thread, s: Value, a: &[Value]) -> R<crate::io::LineArgs> {
    sio_r(th, s)?;
    let args = crate::io::line_args(th, a, true)?;
    match sio_r(th, s)?.encoding() {
        Some(enc) => crate::io::prepare_separator(th, args, enc, enc),
        None => Ok(args),
    }
}
fn read_line_str(th: &mut Thread, s: Value, a: &[Value]) -> R<Option<Value>> {
    let options = line_options(th, s, a)?;
    next_line(th, s, &options)
}
/// Returns the record, excluding the separator when chomping, plus the
/// number of bytes consumed. The caller already applied the character limit.
fn line_range(bytes: &[u8], sep: Option<&[u8]>, chomp: bool) -> Option<(std::ops::Range<usize>, usize)> {
    match sep {
        None => {
            let cut = if chomp && bytes.ends_with(b"\r\n") { 2 }
                else if chomp && bytes.ends_with(b"\n") { 1 }
                else { 0 };
            Some((0..bytes.len() - cut, bytes.len()))
        }
        Some([]) => {
            // Paragraph mode skips initial LF bytes and consumes the full
            // separating run of LF and CRLF sequences.
            let start = bytes.iter().position(|&c| c != b'\n')?;
            for i in start..bytes.len() {
                if bytes[i] != b'\n' { continue; }
                let mut end = i + 1;
                loop {
                    match &bytes[end..] {
                        [b'\n', ..] => end += 1,
                        [b'\r', b'\n', ..] => end += 2,
                        _ => break,
                    }
                }
                if end > i + 1 {
                    let cut = if chomp { i - usize::from(i > start && bytes[i-1] == b'\r') } else { end };
                    return Some((start..cut, end));
                }
            }
            Some((start..bytes.len(), bytes.len()))
        }
        Some(sp) => {
            if let Some(i) = bytes.windows(sp.len()).position(|w| w == sp) {
                let end = i + sp.len();
                let cut = if chomp { i - usize::from(sp.len() == 1 && i > 0 && bytes[i-1] == b'\r') } else { end };
                Some((0..cut, end))
            } else {
                Some((0..bytes.len(), bytes.len()))
            }
        }
    }
}
fn next_line(th: &mut Thread, s: Value, options: &crate::io::LineArgs) -> R<Option<Value>> {
    let x = sio_r(th, s)?;
    if x.pos >= x.bytes().len() { return Ok(None); }
    let enc = x.encoding().unwrap_or(ENC_BINARY);
    let mut rest = &x.bytes()[x.pos..];
    if let Some(limit) = options.limit.filter(|&n| n < rest.len()) {
        let mut i = 0;
        while i < limit {
            i += crate::string::enc_char_len(enc, rest, i).max(1);
        }
        rest = &rest[..i.min(rest.len())];
    }
    let Some((range, n)) = line_range(rest, options.sep.as_deref(), options.chomp) else { return Ok(None) };
    let start = x.pos + range.start;
    x.pos += n;
    x.lineno = x.lineno.wrapping_add(1);
    Ok(Some(str_sub_shared(x.s, start, range.len(), enc)))
}
fn s_gets(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let options = line_options(th, s, a)?;
    if options.limit == Some(0) {
        let x = sio_r(th, s)?;
        if x.s.is_nil() { return Ok(Value::NIL); }
        return Ok(str_from_vec(vec![], x.encoding().unwrap_or(ENC_BINARY)));
    }
    let v = next_line(th, s, &options)?.unwrap_or(Value::NIL);
    set_last_line(th, v);
    Ok(v)
}
fn s_each_line(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    need_block!(th, b, s, "each_line", a);
    let options = line_options(th, s, a)?;
    if options.limit == Some(0) {
        return Err(th.arg_error("invalid limit: 0 for each_line"));
    }
    while let Some(line) = next_line(th, s, &options)? {
        yield1(th, b, line)?;
    }
    Ok(s)
}
fn s_readlines(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let options = line_options(th, s, a)?;
    if options.limit == Some(0) {
        return Err(th.arg_error("invalid limit: 0 for readlines"));
    }
    let _g = root_scope();
    let out = root(ary_new(vec![]));
    while let Some(line) = next_line(th, s, &options)? {
        ary_push(out, line);
    }
    Ok(out)
}
/// The destination may be the IO's own backing string. Copy data before
/// resizing in that case, and never borrow the backing across a Ruby call.
fn copy_into(out: Value, src: Value, start: usize, n: usize, enc: Option<u64>) -> Value {
    if out.is_nil() {
        return str_sub_shared(src, start, n, enc.unwrap_or(ENC_BINARY));
    }
    if src == out {
        let bytes = str_bytes(src)[start..start + n].to_vec();
        str_replace_bytes(out, &bytes);
    } else {
        str_replace_bytes(out, &str_bytes(src)[start..start + n]);
    }
    if let Some(enc) = enc { crate::string::force_enc(out, enc); }
    out
}
fn s_read(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    sio_r(th, s)?;
    check_args(th, a, 0, 2)?;
    let _g = root_scope();
    let out = if arg(a, 1).is_nil() {
        Value::NIL
    } else {
        let st = root(expect_str(th, a[1])?);
        crate::string::modify(th, st)?;
        st
    };
    let n = if arg(a, 0).is_nil() {
        None
    } else {
        let v = expect_int(th, a[0])?;
        if v < 0 { return Err(th.arg_error(format!("negative length {} given", v))); }
        if !out.is_nil() { crate::string::modify(th, out)?; }
        Some(v as usize)
    };
    let x = sio_r(th, s)?;
    let pos = x.pos;
    let rest = x.bytes().len().saturating_sub(pos);
    if rest == 0 {
        if let Some(n) = n {
            if !out.is_nil() { str_replace_bytes(out, &[]); }
            return if n == 0 { Ok(str_from_vec(Vec::new(), ENC_BINARY)) } else { Ok(Value::NIL) };
        }
        if x.s.is_nil() { return Ok(Value::NIL); }
        return Ok(copy_into(out, x.s, 0, 0, x.encoding()));
    }
    let enc = if n.is_some() {
        out.is_nil().then_some(ENC_BINARY)
    } else if out.is_nil() {
        x.encoding()
    } else {
        Some(str_enc(x.s))
    };
    let count = n.unwrap_or(rest).min(rest);
    x.pos += count;
    Ok(copy_into(out, x.s, pos, count, enc))
}
fn s_pread(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    check_args(th, a, 2, 3)?;
    let n = expect_int(th, a[0])?;
    let offset = expect_int(th, a[1])?;
    let out = arg(a, 2);
    if n < 0 { return Err(th.arg_error(format!("negative string size (or size too big): {n}"))); }
    if n == 0 { return Ok(if out.is_nil() { str_from_vec(Vec::new(), ENC_BINARY) } else { out }); }
    if offset < 0 {
        return Err(crate::exception::raise_errno_code(th, libc::EINVAL, &format!("pread: Invalid offset argument: {offset}")));
    }
    let pos = offset as usize;
    if pos >= sio_r(th, s)?.bytes().len() {
        return Err(th.raise(vm().c.eof_error, "end of file reached"));
    }
    let _g = root_scope();
    let out = if out.is_nil() { out } else {
        let st = root(expect_str(th, out)?);
        crate::string::modify(th, st)?;
        st
    };
    let x = sio_r(th, s)?;
    let rest = x.bytes().len().saturating_sub(pos);
    if rest == 0 { return Err(th.raise(vm().c.eof_error, "end of file reached")); }
    Ok(copy_into(out, x.s, pos, rest.min(n as usize), Some(ENC_BINARY)))
}
fn s_partial(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    let kw = th.take_kw();
    let r = call_kw(th, s, intern("read"), a, Value::NIL, kw)?;
    if r.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); }
    Ok(r)
}
fn s_read_nonblock(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let (a, kw) = kwargs(th, a);
    check_args(th, &a, 1, 2)?;
    let r = s_read(th, s, &a, b)?;
    if r.is_nil() && kw_get(th, kw, "exception")? != Some(Value::FALSE) {
        return Err(th.raise(vm().c.eof_error, "end of file reached"));
    }
    Ok(r)
}
fn s_getc(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let x = sio_r(th, s)?;
    if x.pos >= x.bytes().len() { return Ok(Value::NIL); }
    let start = x.pos;
    let enc = x.encoding().unwrap_or(ENC_BINARY);
    let n = crate::string::enc_char_len(enc, x.bytes(), start).max(1).min(x.bytes().len() - start);
    x.pos += n;
    Ok(str_sub_shared(x.s, start, n, enc))
}
fn next_byte(th: &mut Thread, s: Value) -> R {
    let x = sio_r(th, s)?;
    let Some(&byte) = x.bytes().get(x.pos) else { return Ok(Value::NIL) };
    x.pos += 1;
    Ok(fix(byte as i64))
}
fn s_unget(th: &mut Thread, s: Value, c: Value, byte: bool) -> R {
    let _g = root_scope();
    let st = root(sio_r(th, s)?.s);
    modifiable(th, st)?;
    if st.is_nil() || c.is_nil() { return Ok(Value::NIL); }
    let enc = str_enc(st);
    let b = if is_integer(c) {
        if byte {
            vec![if c.is_fixnum() { c.as_fixnum() as u8 } else { big_of(c).to_signed_bytes_le()[0] }]
        } else {
            let n = expect_int(th, c)?;
            if i32::try_from(n).is_err() {
                return Err(th.range_error(format!("integer {n} too {} to convert to `int'", if n < 0 { "small" } else { "big" })));
            }
            if n < 0 {
                vec![n as u8]
            } else {
                let ch = call_str(th, c, "chr", &[crate::string::enc_object(enc)])?;
                str_bytes(expect_str(th, ch)?).to_vec()
            }
        }
    } else {
        let text = root(expect_str(th, c)?);
        if byte { str_bytes(text).to_vec() } else { convert(th, text, enc, false)?.0 }
    };
    if b.is_empty() { return Ok(Value::NIL); }
    modifiable(th, st)?;
    let x = sio_r(th, s)?;
    if x.s != st || is_frozen(st) {
        return Err(th.raise(vm().c.io_error, "not modifiable string"));
    }
    let len = x.bytes().len();
    let pos = x.pos;
    let start = pos.saturating_sub(b.len());
    let size = start + b.len() + len.saturating_sub(pos);
    if size > len { resize(th, st, size)?; }
    let dest = str_bytes(st);
    if pos < len && pos < b.len() { dest.copy_within(pos..len, b.len()); }
    dest[start..start + b.len()].copy_from_slice(&b);
    x.pos = start;
    Ok(Value::NIL)
}
fn s_seek(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    sio(th, s)?;
    check_args(th, a, 1, 2)?;
    let off = expect_int(th, a[0])?;
    let (h, x) = stream(th, s)?;
    if !(h.read || h.write) || !(x.readable || x.writable) {
        return Err(th.raise(vm().c.io_error, "closed stream"));
    }
    let whence = if arg(a, 1).is_nil() { 0 } else { expect_int(th, a[1])? };
    let x = sio(th, s)?;
    let base = match whence {
        0 => 0,
        1 => x.pos as i64,
        2 => x.bytes().len() as i64,
        _ => return Err(crate::exception::raise_errno_code(th, libc::EINVAL, "invalid whence")),
    };
    let Some(p) = base.checked_add(off).filter(|&p| p >= 0) else {
        return Err(crate::exception::raise_errno_code(th, libc::EINVAL, ""));
    };
    x.pos = p as usize;
    Ok(Value::fixnum(0))
}
fn s_truncate(th: &mut Thread, s: Value, a: &[Value], _: Value) -> R {
    sio_w(th, s)?;
    let n = expect_int(th, a[0])?;
    if n < 0 { return Err(crate::exception::raise_errno_code(th, libc::EINVAL, "negative length")); }
    let st = sio_w(th, s)?.s;
    if st.is_nil() { return Ok(Value::FALSE); }
    let _g = root_scope();
    root(st);
    crate::string::modify(th, st)?;
    resize(th, st, n as usize)?;
    Ok(fix(0))
}

pub fn init() {
    let c = define_class("StringIO", vm().c.object);
    include_module(main_thread(), c, vm().c.enumerable).ok();
    cdata(c).alloc = Some(s_alloc);
    def_private(c, "initialize", -1, s_init);
    def_private(c, "initialize_copy", 1, s_copy);
    const_set(c, intern("VERSION"), freeze(str_from("3.2.0")));
    const_set(c, intern("MAX_LENGTH"), fix(i64::MAX));
    def_s(c, "new", -1, |th, c, a, b| {
        let kw = th.take_kw();
        if b.truthy() {
            let name = class_name(c);
            let msg = format!("{}warning: {}::new() does not take block; use {}::open() instead\n", crate::io::warn_site(th), name, name);
            call(th, vm().c.warning, intern("warn"), &[str_from(msg)])?;
        }
        new_instance(th, c, a, b, kw)
    });
    def_s(c, "open", -1, |th, c, a, b| {
        let kw = th.take_kw();
        let _g = root_scope();
        let o = root(new_instance(th, c, a, b, kw)?);
        if !b.truthy() { return Ok(o); }
        let r = yield1(th, b, o);
        let x = sio(th, o)?;
        x.s = Value::NIL;
        x.readable = false;
        x.writable = false;
        r
    });
    def(c, "reopen", -1, |th, s, a, _| {
        check_frozen(th, s)?;
        if a.len() == 1 && !is_string(a[0]) && !th.kw {
            return s_copy(th, s, a, Value::NIL);
        }
        sio(th, s)?;
        s_init(th, s, a, Value::NIL)
    });
    for (n, ar, f) in [
        ("string", 0, (|th, s, _, _| Ok(sio(th, s)?.s)) as RFn),
        ("string=", 1, |th, s, a, _| {
            sio(th, s)?;
            let st = expect_str(th, a[0])?;
            let (h, x) = stream(th, s)?;
            x.s = st;
            wb(h.data, st);
            x.pos = 0;
            x.lineno = 0;
            x.readable = true;
            x.writable = !is_frozen(st);
            x.append = false;
            Ok(st)
        }),
        ("write", -1, s_write),
        ("syswrite", 1, |th, s, a, _| call_str(th, s, "write", a)),
        ("print", -1, |th, s, a, _| {
            if a.is_empty() {
                let l = last_line(th);
                call_str(th, s, "write", &[l])?;
            } else {
                call_str(th, s, "write", a)?;
            }
            let ors = gvar_raw("$\\");
            if ors.truthy() { call_str(th, s, "write", &[ors])?; }
            Ok(Value::NIL)
        }),
        ("<<", 1, |th, s, a, _| { call_str(th, s, "write", a)?; Ok(s) }),
        ("puts", -1, |th, s, a, _| {
            let b = crate::kernel::puts_bytes(th, a)?;
            if !b.is_empty() { call_str(th, s, "write", &[str_from_vec(b, ENC_UTF8)])?; }
            Ok(Value::NIL)
        }),
        ("printf", -1, |th, s, a, b| {
            let st = call_blk(th, vm().c.kernel, intern("format"), a, b)?;
            call_str(th, s, "write", &[st])?;
            Ok(Value::NIL)
        }),
        ("putc", 1, |th, s, a, _| {
            let st = sio_w(th, s)?.s;
            modifiable(th, st)?;
            let v = a[0];
            let ch = if is_string(v) {
                let b = str_bytes(v);
                let n = if b.is_empty() { 0 } else { crate::string::enc_char_len(str_enc(v), b, 0).min(b.len()) };
                str_from_vec(b[..n].to_vec(), str_enc(v))
            } else {
                str_from_vec(vec![expect_int(th, v)? as u8], ENC_BINARY)
            };
            write_string(th, s, ch)?;
            Ok(v)
        }),
        ("gets", -1, s_gets),
        ("readline", -1, |th, s, a, b| { let l = s_gets(th, s, a, b)?; if l.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } Ok(l) }),
        ("each_line", -1, s_each_line),
        ("each", -1, s_each_line),
        ("readlines", -1, s_readlines),
        ("read", -1, s_read),
        ("readpartial", -1, s_partial),
        ("read_nonblock", -1, s_read_nonblock),
        ("sysread", -1, s_partial),
        ("write_nonblock", -1, |th, s, a, _| {
            let (a, _kw) = kwargs(th, a);
            check_args(th, &a, 1, 1)?;
            call_str(th, s, "write", &a)
        }),
        ("pread", -1, s_pread),
        ("each_byte", 0, |th, s, _, b| {
            need_block!(th, b, s, "each_byte", &[]);
            loop {
                let c = next_byte(th, s)?;
                if c.is_nil() { break; }
                yield1(th, b, c)?;
            }
            Ok(s)
        }),
        ("readbyte", 0, |th, s, _, _| {
            let c = next_byte(th, s)?;
            if c.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); }
            Ok(c)
        }),
        ("getc", 0, s_getc),
        ("getch", -1, |th, s, _, b| s_getc(th, s, &[], b)),
        ("getpass", -1, |th, s, a, _| {
            check_args(th, a, 0, 1)?;
            if let Some(&prompt) = a.first().filter(|v| !v.is_nil()) {
                call_str(th, gvar_raw("$stderr"), "write", &[prompt])?;
            }
            let line = read_line_str(th, s, &[])?;
            call_str(th, gvar_raw("$stderr"), "puts", &[])?;
            match line {
                Some(l) => call_str(th, l, "chomp", &[]),
                None => Ok(Value::NIL),
            }
        }),
        ("fcntl", -1, |th, s, _, _| {
            sio(th, s)?;
            Err(th.raise(vm().c.not_implemented_error, "fcntl() function is unimplemented on this machine"))
        }),
        ("each_char", 0, |th, s, _, b| { need_block!(th, b, s, "each_char", &[]); loop { let ch = s_getc(th, s, &[], Value::NIL)?; if ch.is_nil() { break; } yield1(th, b, ch)?; } Ok(s) }),
        ("getbyte", 0, |th, s, _, _| next_byte(th, s)),
        ("readchar", 0, |th, s, _, _| { let ch = s_getc(th, s, &[], Value::NIL)?; if ch.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); } Ok(ch) }),
        ("ungetc", 1, |th, s, a, _| s_unget(th, s, a[0], false)),
        ("ungetbyte", 1, |th, s, a, _| s_unget(th, s, a[0], true)),
        ("eof?", 0, |th, s, _, _| { let x = sio_r(th, s)?; Ok(bool_v(x.pos >= x.bytes().len())) }),
        ("eof", 0, |th, s, _, _| { let x = sio_r(th, s)?; Ok(bool_v(x.pos >= x.bytes().len())) }),
        ("pos", 0, |th, s, _, _| Ok(usz(sio(th, s)?.pos))),
        ("tell", 0, |th, s, _, _| Ok(usz(sio(th, s)?.pos))),
        ("pos=", 1, |th, s, a, _| { let p = expect_int(th, a[0])?; if p < 0 { return Err(crate::exception::raise_errno_code(th, 22, "")); } sio(th, s)?.pos = p as usize; Ok(a[0]) }),
        ("seek", -1, s_seek),
        ("rewind", 0, |th, s, _, _| { let x = sio(th, s)?; x.pos = 0; x.lineno = 0; Ok(Value::fixnum(0)) }),
        ("lineno", 0, |th, s, _, _| Ok(fix(sio(th, s)?.lineno))),
        ("lineno=", 1, |th, s, a, _| { let n = expect_int(th, a[0])?; sio(th, s)?.lineno = n; Ok(a[0]) }),
        ("size", 0, |th, s, _, _| Ok(usz(sio(th, s)?.bytes().len()))),
        ("length", 0, |th, s, _, _| Ok(usz(sio(th, s)?.bytes().len()))),
        ("truncate", 1, s_truncate),
        ("close", 0, |th, s, _, _| {
            sio(th, s)?;
            let h = handle(th, s)?;
            h.read = false;
            h.write = false;
            Ok(Value::NIL)
        }),
        ("close_read", 0, |th, s, _, _| {
            if !sio(th, s)?.readable {
                return Err(th.raise(vm().c.io_error, "closing non-duplex IO for reading"));
            }
            handle(th, s)?.read = false;
            Ok(Value::NIL)
        }),
        ("close_write", 0, |th, s, _, _| {
            if !sio(th, s)?.writable {
                return Err(th.raise(vm().c.io_error, "closing non-duplex IO for writing"));
            }
            handle(th, s)?.write = false;
            Ok(Value::NIL)
        }),
        ("closed?", 0, |th, s, _, _| { let (h, x) = stream(th, s)?; Ok(bool_v(!(h.read || h.write) || !(x.readable || x.writable))) }),
        ("closed_read?", 0, |th, s, _, _| { let (h, x) = stream(th, s)?; Ok(bool_v(!h.read || !x.readable)) }),
        ("closed_write?", 0, |th, s, _, _| { let (h, x) = stream(th, s)?; Ok(bool_v(!h.write || !x.writable)) }),
        ("sync", 0, |th, s, _, _| { sio(th, s)?; Ok(Value::TRUE) }),
        ("sync=", 1, |th, s, a, _| { sio(th, s)?; Ok(a[0]) }),
        ("flush", 0, |th, s, _, _| { sio(th, s)?; Ok(s) }),
        ("fsync", 0, |th, s, _, _| { sio(th, s)?; Ok(Value::fixnum(0)) }),
        ("fileno", 0, |th, s, _, _| { sio(th, s)?; Ok(Value::NIL) }),
        ("tty?", 0, |th, s, _, _| { sio(th, s)?; Ok(Value::FALSE) }),
        ("isatty", 0, |th, s, _, _| { sio(th, s)?; Ok(Value::FALSE) }),
        ("binmode", 0, |th, s, _, _| set_enc(th, s, ENC_BINARY, true)),
        ("set_encoding", -1, s_set_encoding),
        ("external_encoding", 0, |th, s, _, _| Ok(sio(th, s)?.encoding().map(crate::string::enc_object).unwrap_or(Value::NIL))),
        ("internal_encoding", 0, |_, _, _, _| Ok(Value::NIL)),
        ("pid", 0, |th, s, _, _| { sio(th, s)?; Ok(Value::NIL) }),
        ("each_codepoint", 0, |th, s, _, b| {
            need_block!(th, b, s, "each_codepoint", &[]);
            loop {
                let ch = s_getc(th, s, &[], Value::NIL)?;
                if ch.is_nil() { break; }
                let cp = call_str(th, ch, "ord", &[])?;
                yield1(th, b, cp)?;
            }
            Ok(s)
        }),
        ("set_encoding_by_bom", 0, |th, s, _, _| set_bom(th, s)),
    ] {
        def(c, n, ar, f);
    }
    vm().builtin_features.insert("stringio".into(), |_| Ok(()));
    // tmpdir and fileutils are normally provided by the standard library.
    // Keep the fallbacks safe even when they are called before require.
    let dc = vm().c.dir;
    def_s(dc, "tmpdir", 0, |_, _, _, _| Ok(path_string(tmpdir())));
    def_s(dc, "mktmpdir", -1, mktmpdir);
    let fu = define_module("FileUtils");
    for (n, ar, f) in [
        ("mkdir_p", -1, (|th, _, a, _| fu_each(th, a, |p| std::fs::create_dir_all(p))) as RFn),
        ("makedirs", -1, |th, _, a, _| fu_each(th, a, |p| std::fs::create_dir_all(p))),
        ("mkdir", -1, |th, _, a, _| fu_each(th, a, |p| std::fs::create_dir(p))),
        ("rm", -1, |th, _, a, _| fu_each(th, a, |p| std::fs::remove_file(p))),
        ("rm_f", -1, |th, _, a, _| fu_each(th, a, |p| { let _ = std::fs::remove_file(p); Ok(()) })),
        ("rm_r", -1, |th, _, a, _| fu_each(th, a, rm_rf_path)),
        ("rm_rf", -1, |th, _, a, _| fu_each(th, a, |p| { let _ = rm_rf_path(p); Ok(()) })),
        ("remove_entry", -1, |th, _, a, _| fu_each(th, a, rm_rf_path)),
        ("rmdir", -1, |th, _, a, _| fu_each(th, a, |p| std::fs::remove_dir(p))),
        ("touch", -1, |th, _, a, _| fu_each(th, a, |p| std::fs::OpenOptions::new().create(true).append(true).open(p).map(|_| ()))),
        ("cp", -1, |th, _, a, _| transfer(th, a, false)),
        ("mv", -1, |th, _, a, _| transfer(th, a, true)),
        ("pwd", 0, |th, _, _, _| {
            let cwd = std::env::current_dir().map_err(|e| crate::exception::raise_errno(th, &e, ""))?;
            Ok(path_string(cwd))
        }),
    ] {
        def_mf(fu, n, ar, f);
    }
}
fn path_string(path: PathBuf) -> Value {
    str_from_vec(path.into_os_string().into_vec(), default_encoding())
}
fn rm_rf_path(path: &Path) -> std::io::Result<()> {
    if path.symlink_metadata()?.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}
fn fu_each(th: &mut Thread, a: &[Value], f: fn(&Path) -> std::io::Result<()>) -> R {
    let (a, _) = kwargs(th, a);
    check_args(th, &a, 1, 1)?;
    let _g = root_scope();
    let list = root(if is_array(a[0]) { a[0] } else { ary_new(a) });
    // Validate each path before performing any operation. No lossy UTF-8
    // conversion: two distinct POSIX paths must never become aliases.
    let mut paths = vec![];
    let values: Vec<Value> = ary(list).iter().copied().map(root).collect();
    for x in values {
        paths.push(FilePath::get(th, x)?);
    }
    for path in paths {
        f(path.as_path()).map_err(|e| path.error(th, e.raw_os_error().unwrap_or(libc::EIO), ""))?;
    }
    Ok(list)
}
fn transfer(th: &mut Thread, a: &[Value], rename: bool) -> R {
    let (a, _) = kwargs(th, a);
    check_args(th, &a, 2, 2)?;
    let src = FilePath::get(th, a[0])?;
    let mut dst = FilePath::get(th, a[1])?.as_path().to_owned();
    if dst.is_dir() {
        let name = src.as_path().file_name().ok_or_else(|| th.arg_error("invalid source path"))?;
        dst.push(name);
    }
    if let (Ok(x), Ok(y)) = (src.as_path().metadata(), dst.metadata()) {
        if x.dev() == y.dev() && x.ino() == y.ino() {
            return Err(th.arg_error("same file"));
        }
    }
    let result = if rename { std::fs::rename(src.as_path(), dst) } else { copy_file(src.as_path(), &dst) };
    result.map_err(|e| src.error(th, e.raw_os_error().unwrap_or(libc::EIO), ""))?;
    Ok(if rename { fix(0) } else { Value::NIL })
}
fn copy_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut input = std::fs::File::open(src)?;
    let mut output = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dst)?;
    let from = input.metadata()?;
    let to = output.metadata()?;
    if from.dev() == to.dev() && from.ino() == to.ino() {
        return Err(std::io::Error::from_raw_os_error(libc::EINVAL));
    }
    if to.is_file() { output.set_len(0)?; }
    std::io::copy(&mut input, &mut output)?;
    Ok(())
}
fn tmpdir() -> PathBuf {
    for key in ["TMPDIR", "TMP", "TEMP"] {
        let Some(p) = std::env::var_os(key).filter(|p| !p.is_empty()) else { continue };
        let path = PathBuf::from(p);
        let Ok(stat) = path.metadata() else { continue };
        if !stat.is_dir() || stat.mode() & 0o1002 == 0o002 { continue; }
        let raw = crate::sys::cstr_b(path.as_os_str().as_bytes());
        if unsafe { libc::access(raw.as_ptr(), libc::W_OK | libc::X_OK) } == 0 {
            return std::path::absolute(&path).unwrap_or(path);
        }
    }
    PathBuf::from("/tmp")
}
fn tmp_name_part(th: &mut Thread, v: Value) -> R<String> {
    if v.is_nil() { return Ok(String::new()); }
    let v = expect_str(th, v)?;
    // A prefix and suffix are filename components, never path separators.
    Ok(str_bytes(v).iter().copied().filter(|&b| b.is_ascii_alphanumeric() || b",.-_~".contains(&b)).map(char::from).collect())
}
fn mktmpdir(th: &mut Thread, _c: Value, a: &[Value], b: Value) -> R {
    let (a, _) = kwargs(th, a);
    check_args(th, &a, 0, 2)?;
    let _g = root_scope();
    let (prefix, suffix) = match a.first() {
        Some(&v) if is_array(v) => {
            let pre = root(arg(ary(v), 0));
            let suf = root(arg(ary(v), 1));
            (tmp_name_part(th, pre)?, tmp_name_part(th, suf)?)
        }
        Some(&v) if !v.is_nil() => (tmp_name_part(th, v)?, String::new()),
        _ => ("d".to_string(), String::new()),
    };
    let base = if arg(&a, 1).is_nil() { tmpdir() } else { FilePath::get(th, a[1])?.as_path().to_owned() };
    let pid = std::process::id();
    let day = chrono_day();
    let path = loop {
        let mut bytes = [0; 8];
        let n = unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), 0) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted { continue; }
            return Err(crate::exception::raise_errno(th, &err, "getrandom"));
        }
        if n != bytes.len() as isize { continue; }
        let nonce = u64::from_ne_bytes(bytes);
        let p = base.join(format!("{prefix}{day}-{pid}-{nonce:016x}{suffix}"));
        // Never expose a world-readable directory between mkdir and chmod.
        match std::fs::DirBuilder::new().mode(0o700).create(&p) {
            Ok(()) => break p,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(crate::io::path_error(th, e.raw_os_error().unwrap_or(libc::EIO), "mkdir", p.as_os_str().as_bytes(), default_encoding())),
        }
    };
    if b.is_nil() { return Ok(path_string(path)); }
    // Capture the absolute location and identity before yielding: the
    // block may chdir, rename the directory, or replace the original entry.
    let absolute = std::path::absolute(&path).map_err(|e| crate::exception::raise_errno(th, &e, ""))?;
    let dir = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_PATH)
        .open(&absolute).map_err(|e| crate::exception::raise_errno(th, &e, ""))?;
    let r = yield1(th, b, path_string(path));
    if let (Ok(initial), Ok(current)) = (dir.metadata(), absolute.symlink_metadata()) {
        if current.is_dir() && initial.dev() == current.dev() && initial.ino() == current.ino() {
            let _ = std::fs::remove_dir_all(&absolute);
        }
    }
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
