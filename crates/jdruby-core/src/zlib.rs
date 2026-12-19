//! Native half of zlib ("zlib.so"): streaming and one-shot inflate/deflate in zlib, gzip
//! and raw formats plus crc32/adler32, on the system libz (dlopen'ed at
//! require time, so jdruby does not link libz). The Zlib classes
//! (Inflate/Deflate/GzipReader/GzipWriter, errors) are Ruby in lib/zlib.rb.
use crate::util::*;
use jdruby_runtime::*;
use std::ffi::c_void;

#[repr(C)]
struct ZStream {
    next_in: *const u8,
    avail_in: u32,
    total_in: u64,
    next_out: *mut u8,
    avail_out: u32,
    total_out: u64,
    msg: *const i8,
    state: *mut c_void,
    zalloc: *mut c_void,
    zfree: *mut c_void,
    opaque: *mut c_void,
    data_type: i32,
    adler: u64,
    reserved: u64,
}
extern "C" {
    fn dlopen(f: *const i8, flags: i32) -> *mut c_void;
    fn dlsym(h: *mut c_void, s: *const i8) -> *mut c_void;
}
type InitInfl = unsafe extern "C" fn(*mut ZStream, i32, *const i8, i32) -> i32;
type InitDefl = unsafe extern "C" fn(*mut ZStream, i32, i32, i32, i32, i32, *const i8, i32) -> i32;
type Step = unsafe extern "C" fn(*mut ZStream, i32) -> i32;
type End = unsafe extern "C" fn(*mut ZStream) -> i32;
type SetDict = unsafe extern "C" fn(*mut ZStream, *const u8, u32) -> i32;
type Params = unsafe extern "C" fn(*mut ZStream, i32, i32) -> i32;
type DeflateCopy = unsafe extern "C" fn(*mut ZStream, *mut ZStream) -> i32;
type Combine = unsafe extern "C" fn(u64, u64, libc::off_t) -> u64;
type Sum = unsafe extern "C" fn(u64, *const u8, u32) -> u64;
type Ver = unsafe extern "C" fn() -> *const i8;
struct Lib {
    inflate_init: InitInfl,
    inflate: Step,
    inflate_end: End,
    deflate_init: InitDefl,
    deflate: Step,
    deflate_end: End,
    crc32: Sum,
    adler32: Sum,
    version: Ver,
    inflate_dict: SetDict,
    deflate_dict: SetDict,
    inflate_sync: End,
    inflate_sync_point: End,
    deflate_params: Params,
    deflate_copy: DeflateCopy,
    crc_combine: Combine,
    adler_combine: Combine,
}
static mut LIB: Option<Lib> = None;
fn lib(th: &mut Thread) -> R<&'static Lib> {
    unsafe {
        if let Some(l) = (*(&raw const LIB)).as_ref() {
            return Ok(l);
        }
        let mut h = dlopen(c"libz.so.1".as_ptr(), 2);
        if h.is_null() {
            h = dlopen(c"libz.so".as_ptr(), 2);
        }
        if h.is_null() {
            return Err(th.raise(vm().c.load_error, "jdruby zlib: cannot dlopen libz.so.1"));
        }
        let s = |n: &std::ffi::CStr| dlsym(h, n.as_ptr());
        let names = [
            c"inflateInit2_", c"inflate", c"inflateEnd", c"deflateInit2_", c"deflate", c"deflateEnd",
            c"crc32", c"adler32", c"zlibVersion", c"inflateSetDictionary", c"deflateSetDictionary",
            c"inflateSync", c"inflateSyncPoint", c"deflateParams", c"crc32_combine", c"adler32_combine",
            c"deflateCopy",
        ];
        let p: Vec<*mut c_void> = names.iter().map(|n| s(n)).collect();
        if p.iter().any(|x| x.is_null()) {
            return Err(th.raise(vm().c.load_error, "jdruby zlib: libz lacks required symbols"));
        }
        LIB = Some(Lib {
            inflate_init: std::mem::transmute::<*mut c_void, InitInfl>(p[0]),
            inflate: std::mem::transmute::<*mut c_void, Step>(p[1]),
            inflate_end: std::mem::transmute::<*mut c_void, End>(p[2]),
            deflate_init: std::mem::transmute::<*mut c_void, InitDefl>(p[3]),
            deflate: std::mem::transmute::<*mut c_void, Step>(p[4]),
            deflate_end: std::mem::transmute::<*mut c_void, End>(p[5]),
            crc32: std::mem::transmute::<*mut c_void, Sum>(p[6]),
            adler32: std::mem::transmute::<*mut c_void, Sum>(p[7]),
            version: std::mem::transmute::<*mut c_void, Ver>(p[8]),
            inflate_dict: std::mem::transmute::<*mut c_void, SetDict>(p[9]),
            deflate_dict: std::mem::transmute::<*mut c_void, SetDict>(p[10]),
            inflate_sync: std::mem::transmute::<*mut c_void, End>(p[11]),
            inflate_sync_point: std::mem::transmute::<*mut c_void, End>(p[12]),
            deflate_params: std::mem::transmute::<*mut c_void, Params>(p[13]),
            crc_combine: std::mem::transmute::<*mut c_void, Combine>(p[14]),
            adler_combine: std::mem::transmute::<*mut c_void, Combine>(p[15]),
            deflate_copy: std::mem::transmute::<*mut c_void, DeflateCopy>(p[16]),
        });
        Ok((*(&raw const LIB)).as_ref().unwrap())
    }
}
fn new_stream() -> ZStream {
    ZStream { next_in: std::ptr::null(), avail_in: 0, total_in: 0, next_out: std::ptr::null_mut(), avail_out: 0, total_out: 0, msg: std::ptr::null(), state: std::ptr::null_mut(), zalloc: std::ptr::null_mut(), zfree: std::ptr::null_mut(), opaque: std::ptr::null_mut(), data_type: 0, adler: 0, reserved: 0 }
}
fn zerr(th: &mut Thread, code: i32, msg: &str) -> Exc {
    let z = const_get_own(vm().c.object, intern("Zlib")).unwrap_or(vm().c.object);
    let name = match code {
        1 => "StreamEnd",
        2 => "NeedDict",
        -2 => "StreamError",
        -3 => "DataError",
        -4 => "MemError",
        -5 => "BufError",
        -6 => "VersionError",
        _ => "Error",
    };
    let c = const_get_own(z, intern(name)).or_else(|| const_get_own(z, intern("Error"))).unwrap_or(vm().c.runtime_error);
    th.raise(c, msg.to_string())
}
// Both one-shot and streaming operations ultimately construct a JDGC
// String whose length must fit below u32::MAX. Let libz callers report
// MemError instead of reaching the buffer size assertion on expansion.
fn append_output(out: &mut Vec<u8>, bytes: &[u8]) -> bool {
    if bytes.len() >= (u32::MAX as usize).saturating_sub(out.len()) || out.try_reserve(bytes.len()).is_err() {
        return false;
    }
    out.extend_from_slice(bytes);
    true
}
/// Inflates `data` with `wbits` (15 zlib, 31 gzip, 47 auto, -15 raw).
/// Returns (output, bytes of input consumed).
fn inflate(th: &mut Thread, data: &[u8], wbits: i32) -> R<(Vec<u8>, usize)> {
    let l = lib(th)?;
    let size = input_len(th, data)?;
    let mut z = new_stream();
    let r = unsafe { (l.inflate_init)(&mut z, wbits, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
    if r != 0 {
        return Err(zerr(th, r, "inflateInit failed"));
    }
    let mut out = Vec::new();
    z.next_in = data.as_ptr();
    z.avail_in = size;
    let mut buf = vec![0u8; 65536];
    loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe { (l.inflate)(&mut z, 0) };
        let n = buf.len() - z.avail_out as usize;
        if !append_output(&mut out, &buf[..n]) {
            unsafe { (l.inflate_end)(&mut z) };
            return Err(zerr(th, -4, "insufficient memory"));
        }
        if r == 1 {
            break;
        }
        if r != 0 {
            let msg = if z.msg.is_null() { "invalid compressed data".to_string() } else { unsafe { std::ffi::CStr::from_ptr(z.msg) }.to_string_lossy().into_owned() };
            unsafe { (l.inflate_end)(&mut z) };
            if r == -5 {
                return Err(zerr(th, r, "buffer error"));
            }
            return Err(zerr(th, r, &msg));
        }
        if z.avail_in == 0 && n == 0 {
            unsafe { (l.inflate_end)(&mut z) };
            return Err(zerr(th, -5, "buffer error"));
        }
    }
    let used = data.len() - z.avail_in as usize;
    unsafe { (l.inflate_end)(&mut z) };
    Ok((out, used))
}
fn deflate(th: &mut Thread, data: &[u8], level: i32, wbits: i32, strategy: i32) -> R<Vec<u8>> {
    let l = lib(th)?;
    let size = input_len(th, data)?;
    let mut z = new_stream();
    let r = unsafe { (l.deflate_init)(&mut z, level, 8, wbits, 8, strategy, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
    if r != 0 {
        return Err(zerr(th, r, "deflateInit failed"));
    }
    let mut out = Vec::new();
    z.next_in = data.as_ptr();
    z.avail_in = size;
    let mut buf = vec![0u8; 65536];
    loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe { (l.deflate)(&mut z, 4) };
        let n = buf.len() - z.avail_out as usize;
        if !append_output(&mut out, &buf[..n]) {
            unsafe { (l.deflate_end)(&mut z) };
            return Err(zerr(th, -4, "insufficient memory"));
        }
        if r == 1 {
            break;
        }
        if r != 0 {
            unsafe { (l.deflate_end)(&mut z) };
            return Err(zerr(th, r, "deflate failed"));
        }
    }
    unsafe { (l.deflate_end)(&mut z) };
    Ok(out)
}
// libz keeps a pointer to its original z_stream. A boxed, GC-owned payload
// keeps the address stable and releases native buffers even without #close.
struct Stream {
    z: ZStream,
    end: End,
    inflating: bool,
    footprint: usize,
}
impl Stream {
    fn close(&mut self) {
        if !self.z.state.is_null() {
            unsafe { (self.end)(&mut self.z) };
            self.z.state = std::ptr::null_mut();
        }
    }
}
impl Payload for Stream {
    fn external_size(&self) -> usize { self.footprint }
}
impl Drop for Stream {
    fn drop(&mut self) { self.close() }
}
fn stream(th: &mut Thread, h: Value, inflating: Option<bool>) -> R<&'static mut ZStream> {
    let Some(s) = typed::<Stream>(h) else { return Err(th.type_error("invalid zlib stream")) };
    if s.z.state.is_null() || inflating.is_some_and(|kind| kind != s.inflating) {
        return Err(zerr(th, -2, "stream is not ready"));
    }
    Ok(&mut s.z)
}
fn input_len(th: &mut Thread, data: &[u8]) -> R<u32> {
    u32::try_from(data.len()).map_err(|_| th.range_error("input too long for zlib"))
}
fn clear_buffers(z: &mut ZStream) {
    z.next_in = std::ptr::null();
    z.avail_in = 0;
    z.next_out = std::ptr::null_mut();
    z.avail_out = 0;
}
fn msg(z: &ZStream, fallback: &str) -> String {
    if z.msg.is_null() {
        fallback.into()
    } else {
        unsafe { std::ffi::CStr::from_ptr(z.msg) }.to_string_lossy().into_owned()
    }
}
/// Collect all bytes produced by a call to deflate or deflateParams.
fn deflate_step(th: &mut Thread, z: &mut ZStream, data: &[u8], flush: i32, params: Option<(i32, i32)>) -> R<Vec<u8>> {
    let l = lib(th)?;
    let mut out = Vec::new();
    z.avail_in = input_len(th, data)?;
    z.next_in = data.as_ptr();
    let mut buf = vec![0u8; 65536];
    loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe {
            match params {
                Some((lv, st)) => (l.deflate_params)(z, lv, st),
                None => (l.deflate)(z, flush),
            }
        };
        let n = buf.len() - z.avail_out as usize;
        if !append_output(&mut out, &buf[..n]) {
            clear_buffers(z);
            return Err(zerr(th, -4, "insufficient memory"));
        }
        if r == 1 || (r == 0 && params.is_some()) {
            break;
        }
        if r != 0 && (r != -5 || z.avail_in != 0 && n == 0) {
            clear_buffers(z);
            return Err(zerr(th, r, &msg(z, "stream error")));
        }
        if z.avail_in == 0 && z.avail_out != 0 {
            break;
        }
    }
    clear_buffers(z);
    Ok(out)
}
/// Return the unconsumed byte count even on Z_NEED_DICT or Z_DATA_ERROR.
/// Ruby can resume with a dictionary or use inflateSync on the remainder.
fn inflate_step(th: &mut Thread, z: &mut ZStream, data: &[u8]) -> R<(Vec<u8>, i32, usize)> {
    let l = lib(th)?;
    let mut out = Vec::new();
    z.avail_in = input_len(th, data)?;
    z.next_in = data.as_ptr();
    let mut buf = vec![0u8; 65536];
    let code = loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe { (l.inflate)(z, 0) };
        let n = buf.len() - z.avail_out as usize;
        if !append_output(&mut out, &buf[..n]) {
            clear_buffers(z);
            return Err(zerr(th, -4, "insufficient memory"));
        }
        if r == -5 || (r == 0 && z.avail_in == 0 && z.avail_out != 0) {
            break 0;
        }
        if r != 0 {
            break r;
        }
    };
    let rest = z.avail_in as usize;
    clear_buffers(z);
    Ok((out, code, rest))
}
fn bytes_arg(th: &mut Thread, v: Value) -> R<Vec<u8>> {
    let s = expect_str(th, v)?;
    Ok(str_bytes(s).to_vec())
}
fn int_or(th: &mut Thread, a: &[Value], i: usize, d: i64) -> R<i64> {
    match a.get(i) {
        Some(&v) if !v.is_nil() => expect_int(th, v),
        _ => Ok(d),
    }
}
fn checksum(th: &mut Thread, a: &[Value], f: Sum) -> R {
    check_args(th, a, 0, 2)?;
    let initial = unsafe { f(0, std::ptr::null(), 0) };
    let mut sum = int_or(th, a, 1, initial as i64)? as u32 as u64;
    let Some(&s) = a.first().filter(|v| !v.is_nil()) else { return Ok(fix(initial as i64)); };
    let mut add = |th: &mut Thread, value: Value| -> R<()> {
        let string = expect_str(th, value)?;
        for part in str_bytes(string).chunks(u32::MAX as usize) {
            sum = unsafe { f(sum, part.as_ptr(), part.len() as u32) };
        }
        Ok(())
    };
    if is_a(s, vm().c.io) {
        loop {
            let chunk = call_str(th, s, "read", &[fix(8192)])?;
            if chunk.is_nil() { break; }
            add(th, chunk)?;
        }
    } else {
        add(th, s)?;
    }
    Ok(fix(sum as i64))
}
fn define() {
    let z = define_module("Zlib");
    let n = define_module_under(z, "Native");
    // Zlib::Native.inflate(data, wbits) -> [out, consumed]
    def_s(n, "inflate", 2, |th, _, a, _| {
        let d = bytes_arg(th, a[0])?;
        let w = crate::io::io_int(th, a[1])?;
        let (out, used) = inflate(th, &d, w)?;
        Ok(ary_new(vec![str_from_vec(out, ENC_BINARY), usz(used)]))
    });
    // Zlib::Native.deflate(data, level, wbits, strategy) -> out
    def_s(n, "deflate", 4, |th, _, a, _| {
        let d = bytes_arg(th, a[0])?;
        let lv = crate::io::io_int(th, a[1])?;
        let w = crate::io::io_int(th, a[2])?;
        let st = crate::io::io_int(th, a[3])?;
        Ok(str_from_vec(deflate(th, &d, lv, w, st)?, ENC_BINARY))
    });
    def_s(n, "deflate_new", 4, |th, _, a, _| {
        let l = lib(th)?;
        let lv = crate::io::io_int(th, a[0])?;
        let w = crate::io::io_int(th, a[1])?;
        let mem = crate::io::io_int(th, a[2])?;
        let st = crate::io::io_int(th, a[3])?;
        let mut handle = Box::new(Stream { z: new_stream(), end: l.deflate_end, inflating: false, footprint: 0 });
        let rc = unsafe { (l.deflate_init)(&mut handle.z, lv, 8, w, mem, st, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
        if rc != 0 { return Err(zerr(th, rc, "stream error")) }
        // zlib allocates four window-sized regions plus the memory-level tables.
        handle.footprint = (1 << ((w.unsigned_abs() & 15) + 2)) + (1 << (mem + 9)) + 6144;
        Ok(typed_new(vm().c.object, Kind::Data, handle))
    });
    def_s(n, "deflate_step", 3, |th, _, a, _| {
        let d = bytes_arg(th, a[1])?;
        let f = crate::io::io_int(th, a[2])?;
        let z = stream(th, a[0], Some(false))?;
        Ok(str_from_vec(deflate_step(th, z, &d, f, None)?, ENC_BINARY))
    });
    // deflateCopy duplicates libz's private window and pending bit buffer.
    // Both z_stream addresses must remain stable after the copy.
    def_s(n, "deflate_copy", 1, |th, _, a, _| {
        let l = lib(th)?;
        let Some(src) = typed::<Stream>(a[0]) else { return Err(th.type_error("invalid zlib stream")) };
        if src.z.state.is_null() || src.inflating { return Err(zerr(th, -2, "stream is not ready")) }
        let mut copy = Box::new(Stream { z: new_stream(), end: l.deflate_end, inflating: false, footprint: src.footprint });
        let rc = unsafe { (l.deflate_copy)(&mut copy.z, &mut src.z) };
        if rc != 0 {
            // A failed first allocation can leave a shallow pointer to src.
            copy.z.state = std::ptr::null_mut();
            return Err(zerr(th, rc, "deflate copy failed"));
        }
        Ok(typed_new(vm().c.object, Kind::Data, copy))
    });
    def_s(n, "deflate_params", 3, |th, _, a, _| {
        let lv = crate::io::io_int(th, a[1])?;
        let st = crate::io::io_int(th, a[2])?;
        let z = stream(th, a[0], Some(false))?;
        Ok(str_from_vec(deflate_step(th, z, &[], 0, Some((lv, st)))?, ENC_BINARY))
    });
    def_s(n, "inflate_new", 1, |th, _, a, _| {
        let l = lib(th)?;
        let w = crate::io::io_int(th, a[0])?;
        let mut handle = Box::new(Stream { z: new_stream(), end: l.inflate_end, inflating: true, footprint: 40960 });
        let rc = unsafe { (l.inflate_init)(&mut handle.z, w, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
        if rc != 0 { return Err(zerr(th, rc, "stream error")) }
        Ok(typed_new(vm().c.object, Kind::Data, handle))
    });
    def_s(n, "inflate_step", 2, |th, _, a, _| {
        let d = bytes_arg(th, a[1])?;
        let z = stream(th, a[0], Some(true))?;
        let (o, code, rest) = inflate_step(th, z, &d)?;
        let error = if code < 0 { str_from(msg(z, "invalid compressed data")) } else { Value::NIL };
        let _g = root_scope();
        root(error);
        Ok(ary_new(vec![root(str_from_vec(o, ENC_BINARY)), fix(code as i64), usz(rest), error]))
    });
    def_s(n, "inflate_sync", 2, |th, _, a, _| {
        let l = lib(th)?;
        let data = bytes_arg(th, a[1])?;
        let z = stream(th, a[0], Some(true))?;
        z.avail_in = input_len(th, &data)?;
        z.next_in = data.as_ptr();
        let rc = unsafe { (l.inflate_sync)(z) };
        let rest = z.avail_in as usize;
        clear_buffers(z);
        if !matches!(rc, 0 | -3 | -5) { return Err(zerr(th, rc, "stream error")) }
        Ok(ary_new(vec![bool_v(rc == 0), usz(rest)]))
    });
    def_s(n, "inflate_sync_point", 1, |th, _, a, _| {
        let l = lib(th)?;
        let z = stream(th, a[0], Some(true))?;
        let rc = unsafe { (l.inflate_sync_point)(z) };
        if rc < 0 { return Err(zerr(th, rc, "stream error")) }
        Ok(bool_v(rc == 1))
    });
    def_s(n, "set_dictionary", 2, |th, _, a, _| {
        let l = lib(th)?;
        let d = bytes_arg(th, a[1])?;
        let len = input_len(th, &d)?;
        let Some(h) = typed::<Stream>(a[0]) else { return Err(th.type_error("invalid zlib stream")) };
        if h.z.state.is_null() { return Err(zerr(th, -2, "stream is not ready")) }
        let setter = if h.inflating { l.inflate_dict } else { l.deflate_dict };
        let rc = unsafe { setter(&mut h.z, d.as_ptr(), len) };
        if rc != 0 { return Err(zerr(th, rc, if rc == -3 { "data error" } else { "stream error" })) }
        Ok(a[1])
    });
    def_s(n, "stats", 1, |th, _, a, _| {
        let z = stream(th, a[0], None)?;
        Ok(ary_new(vec![fix(z.total_in as i64), fix(z.total_out as i64), fix(z.adler as i64), fix(z.data_type as i64)]))
    });
    def_s(n, "close", 1, |th, _, a, _| {
        let Some(h) = typed::<Stream>(a[0]) else { return Err(th.type_error("invalid zlib stream")) };
        h.close();
        Ok(Value::NIL)
    });
    fn combine(th: &mut Thread, a: &[Value], f: Combine) -> R {
        let x = expect_int(th, a[0])? as u64;
        let y = expect_int(th, a[1])? as u64;
        let len = expect_int(th, a[2])?;
        if len < 0 { return Err(th.arg_error("negative length")) }
        Ok(int_from_i128(unsafe { f(x, y, len as _) } as i128))
    }
    def_mf(z, "crc32_combine", 3, |th, _, a, _| {
        let l = lib(th)?;
        combine(th, a, l.crc_combine)
    });
    def_mf(z, "adler32_combine", 3, |th, _, a, _| {
        let l = lib(th)?;
        combine(th, a, l.adler_combine)
    });
    def_mf(z, "crc32", -1, |th, _, a, _| {
        let f = lib(th)?.crc32;
        checksum(th, a, f)
    });
    def_mf(z, "adler32", -1, |th, _, a, _| {
        let f = lib(th)?.adler32;
        checksum(th, a, f)
    });
    def_s(n, "max_char_size", 1, |th, _, a, _| {
        use crate::string::MbKind::*;
        let enc = crate::string::enc_from_value(th, a[0])?;
        Ok(fix(match crate::string::mb_kind(enc) {
            Single => 1,
            Cesu8 => 6,
            Sjis | Gbk | Big5 | Euc2 => 2,
            EucJp => 3,
            _ => 4,
        }))
    });
    // GzipReader#getc and #gets(limit) consume whole characters, while
    // #read(length) always counts bytes.
    def_s(n, "char_boundary", 4, |th, _, a, _| {
        let string = expect_str(th, a[0])?;
        let start = expect_int(th, a[1])?.max(0) as usize;
        let limit = expect_int(th, a[2])?.max(0) as usize;
        let kind = crate::string::mb_kind(crate::string::enc_from_value(th, a[3])?);
        let bytes = str_bytes(string);
        let mut pos = start;
        while pos < bytes.len() && pos - start < limit {
            pos += crate::string::kind_char_len(kind, bytes, pos);
        }
        Ok(usz(pos - start))
    });
    // Ruby wrappers would update their own $_ instead of the caller's.
    def_private(singleton_class_of(n).unwrap(), "install_reader", 1, |th, _, a, _| {
        let c = a[0];
        if !is_class(c) { return Err(th.type_error("expected a Class")); }
        let gets = |th: &mut Thread, s: Value, a: &[Value], _b: Value| -> R {
            let line = call(th, s, intern("read_next_line"), a)?;
            if !line.is_nil() { set_last_line(th, line); }
            Ok(line)
        };
        def(c, "gets", -1, gets);
        def(c, "readline", -1, |th, s, a, _| {
            let line = call(th, s, intern("read_next_line"), a)?;
            if line.is_nil() { return Err(th.raise(vm().c.eof_error, "end of file reached")); }
            set_last_line(th, line);
            Ok(line)
        });
        Ok(Value::NIL)
    });
    def_mf(z, "zlib_version", 0, |th, _, _, _| {
        let l = lib(th)?;
        Ok(str_from(unsafe { std::ffi::CStr::from_ptr((l.version)()) }.to_string_lossy()))
    });
}
pub fn init() {
    vm().builtin_features.insert("zlib.so".into(), |th| {
        lib(th)?;
        define();
        Ok(())
    });
}
