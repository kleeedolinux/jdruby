//! Native half of zlib ("zlib.so"): one-shot inflate/deflate in zlib, gzip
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
        let names = [c"inflateInit2_", c"inflate", c"inflateEnd", c"deflateInit2_", c"deflate", c"deflateEnd", c"crc32", c"adler32", c"zlibVersion"];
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
/// Inflates `data` with `wbits` (15 zlib, 31 gzip, 47 auto, -15 raw).
/// Returns (output, bytes of input consumed).
fn inflate(th: &mut Thread, data: &[u8], wbits: i32) -> R<(Vec<u8>, usize)> {
    let l = lib(th)?;
    let mut z = new_stream();
    let r = unsafe { (l.inflate_init)(&mut z, wbits, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
    if r != 0 {
        return Err(zerr(th, r, "inflateInit failed"));
    }
    let mut out: Vec<u8> = Vec::with_capacity(data.len() * 3 + 64);
    z.next_in = data.as_ptr();
    z.avail_in = data.len() as u32;
    let mut buf = vec![0u8; 65536];
    loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe { (l.inflate)(&mut z, 0) };
        let n = buf.len() - z.avail_out as usize;
        out.extend_from_slice(&buf[..n]);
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
    let mut z = new_stream();
    let r = unsafe { (l.deflate_init)(&mut z, level, 8, wbits, 8, strategy, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
    if r != 0 {
        return Err(zerr(th, r, "deflateInit failed"));
    }
    let mut out = Vec::new();
    z.next_in = data.as_ptr();
    z.avail_in = data.len() as u32;
    let mut buf = vec![0u8; 65536];
    loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe { (l.deflate)(&mut z, 4) };
        let n = buf.len() - z.avail_out as usize;
        out.extend_from_slice(&buf[..n]);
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
// ---- streaming deflate (Zlib::Deflate#deflate/#flush, GzipWriter#flush) -----------------
// Streams live in a handle table (boxed: libz keeps pointers into the struct); a stream is
// freed by deflate_end (Deflate#finish/#close) and reused afterwards.
static mut DSTREAMS: Vec<Option<Box<ZStream>>> = Vec::new();
fn dstreams() -> &'static mut Vec<Option<Box<ZStream>>> {
    unsafe { &mut *(&raw mut DSTREAMS) }
}
fn dstream(th: &mut Thread, h: Value) -> R<&'static mut ZStream> {
    let i = expect_int(th, h)? as usize;
    match dstreams().get_mut(i).and_then(|s| s.as_mut()) {
        Some(z) => Ok(&mut **z),
        None => Err(zerr(th, -2, "stream is not ready")),
    }
}
/// Runs deflate(flush) over `data`, collecting all output (flush: 0 none, 2 sync, 3 full, 4 finish).
fn deflate_step(th: &mut Thread, z: &mut ZStream, data: &[u8], flush: i32) -> R<Vec<u8>> {
    let l = lib(th)?;
    let mut out = Vec::new();
    z.next_in = data.as_ptr();
    z.avail_in = data.len() as u32;
    let mut buf = vec![0u8; 65536];
    loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe { (l.deflate)(z, flush) };
        let n = buf.len() - z.avail_out as usize;
        out.extend_from_slice(&buf[..n]);
        if r == 1 {
            break;
        }
        if r != 0 && r != -5 {
            return Err(zerr(th, r, "deflate failed"));
        }
        // all input taken and (for a flush) the output buffer was not filled: done
        if z.avail_in == 0 && z.avail_out != 0 {
            break;
        }
    }
    z.next_in = std::ptr::null();
    Ok(out)
}
// streaming inflate: same table discipline as deflate
static mut ISTREAMS: Vec<Option<Box<ZStream>>> = Vec::new();
fn istreams() -> &'static mut Vec<Option<Box<ZStream>>> {
    unsafe { &mut *(&raw mut ISTREAMS) }
}
/// Feeds `data`; returns (output, stream ended, bytes of `data` not consumed).
fn inflate_step(th: &mut Thread, z: &mut ZStream, data: &[u8]) -> R<(Vec<u8>, bool, usize)> {
    let l = lib(th)?;
    let mut out = Vec::new();
    z.next_in = data.as_ptr();
    z.avail_in = data.len() as u32;
    let mut buf = vec![0u8; 65536];
    let mut ended = false;
    loop {
        z.next_out = buf.as_mut_ptr();
        z.avail_out = buf.len() as u32;
        let r = unsafe { (l.inflate)(z, 0) };
        let n = buf.len() - z.avail_out as usize;
        out.extend_from_slice(&buf[..n]);
        if r == 1 {
            ended = true;
            break;
        }
        if r == -5 || (r == 0 && z.avail_in == 0 && z.avail_out != 0) {
            break; // needs more input
        }
        if r != 0 {
            let msg = if z.msg.is_null() { "invalid compressed data".to_string() } else { unsafe { std::ffi::CStr::from_ptr(z.msg) }.to_string_lossy().into_owned() };
            return Err(zerr(th, r, &msg));
        }
    }
    let rest = z.avail_in as usize;
    z.next_in = std::ptr::null();
    Ok((out, ended, rest))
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
fn define() {
    let z = define_module("Zlib");
    let n = define_module_under(z, "Native");
    // Zlib::Native.inflate(data, wbits) -> [out, consumed]
    def_s(n, "inflate", 2, |th, _, a, _| {
        let d = bytes_arg(th, a[0])?;
        let w = expect_int(th, a[1])? as i32;
        let (out, used) = inflate(th, &d, w)?;
        Ok(ary_new(vec![str_from_vec(out, ENC_BINARY), usz(used)]))
    });
    // Zlib::Native.deflate(data, level, wbits, strategy) -> out
    def_s(n, "deflate", 4, |th, _, a, _| {
        let d = bytes_arg(th, a[0])?;
        let lv = expect_int(th, a[1])? as i32;
        let w = expect_int(th, a[2])? as i32;
        let st = expect_int(th, a[3])? as i32;
        Ok(str_from_vec(deflate(th, &d, lv, w, st)?, ENC_BINARY))
    });
    // Zlib::Native.deflate_new(level, wbits, strategy) -> handle
    def_s(n, "deflate_new", 3, |th, _, a, _| {
        let l = lib(th)?;
        let (lv, w, st) = (expect_int(th, a[0])? as i32, expect_int(th, a[1])? as i32, expect_int(th, a[2])? as i32);
        let mut z = Box::new(new_stream());
        let r = unsafe { (l.deflate_init)(&mut *z, lv, 8, w, 8, st, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
        if r != 0 {
            return Err(zerr(th, r, "deflateInit failed"));
        }
        let t = dstreams();
        let i = match t.iter().position(|s| s.is_none()) {
            Some(i) => {
                t[i] = Some(z);
                i
            }
            None => {
                t.push(Some(z));
                t.len() - 1
            }
        };
        Ok(usz(i))
    });
    // Zlib::Native.deflate_step(handle, data, flush) -> compressed output so far
    def_s(n, "deflate_step", 3, |th, _, a, _| {
        let d = bytes_arg(th, a[1])?;
        let f = expect_int(th, a[2])? as i32;
        let z = dstream(th, a[0])?;
        Ok(str_from_vec(deflate_step(th, z, &d, f)?, ENC_BINARY))
    });
    // Zlib::Native.deflate_end(handle) -> nil (frees the stream)
    def_s(n, "deflate_end", 1, |th, _, a, _| {
        let i = expect_int(th, a[0])? as usize;
        if let Some(mut z) = dstreams().get_mut(i).and_then(|s| s.take()) {
            let l = lib(th)?;
            unsafe { (l.deflate_end)(&mut *z) };
        }
        Ok(Value::NIL)
    });
    // Zlib::Native.inflate_new(wbits) -> handle
    def_s(n, "inflate_new", 1, |th, _, a, _| {
        let l = lib(th)?;
        let w = expect_int(th, a[0])? as i32;
        let mut z = Box::new(new_stream());
        let r = unsafe { (l.inflate_init)(&mut *z, w, c"1.2.11".as_ptr(), std::mem::size_of::<ZStream>() as i32) };
        if r != 0 {
            return Err(zerr(th, r, "inflateInit failed"));
        }
        let t = istreams();
        let i = match t.iter().position(|s| s.is_none()) {
            Some(i) => {
                t[i] = Some(z);
                i
            }
            None => {
                t.push(Some(z));
                t.len() - 1
            }
        };
        Ok(usz(i))
    });
    // Zlib::Native.inflate_step(handle, data) -> [output, ended, unconsumed byte count]
    def_s(n, "inflate_step", 2, |th, _, a, _| {
        let d = bytes_arg(th, a[1])?;
        let i = expect_int(th, a[0])? as usize;
        let Some(z) = istreams().get_mut(i).and_then(|s| s.as_mut()) else { return Err(zerr(th, -2, "stream is not ready")) };
        let z: &mut ZStream = z;
        let (o, ended, rest) = inflate_step(th, z, &d)?;
        Ok(ary_new(vec![str_from_vec(o, ENC_BINARY), bool_v(ended), usz(rest)]))
    });
    def_s(n, "inflate_end", 1, |th, _, a, _| {
        let i = expect_int(th, a[0])? as usize;
        if let Some(mut z) = istreams().get_mut(i).and_then(|s| s.take()) {
            let l = lib(th)?;
            unsafe { (l.inflate_end)(&mut *z) };
        }
        Ok(Value::NIL)
    });
    def_mf(z, "crc32", -1, |th, _, a, _| {
        let l = lib(th)?;
        let init = int_or(th, a, 1, 0)? as u64;
        let Some(&s) = a.first().filter(|v| !v.is_nil()) else { return Ok(fix(0)) };
        let d = bytes_arg(th, s)?;
        Ok(int_from_i128(unsafe { (l.crc32)(init, d.as_ptr(), d.len() as u32) } as i128))
    });
    def_mf(z, "adler32", -1, |th, _, a, _| {
        let l = lib(th)?;
        let init = int_or(th, a, 1, 1)? as u64;
        let Some(&s) = a.first().filter(|v| !v.is_nil()) else { return Ok(fix(1)) };
        let d = bytes_arg(th, s)?;
        Ok(int_from_i128(unsafe { (l.adler32)(init, d.as_ptr(), d.len() as u32) } as i128))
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
