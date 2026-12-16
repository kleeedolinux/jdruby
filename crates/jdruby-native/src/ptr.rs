//! `Native::Pointer`: an address plus optional bounds and ownership.
//!
//! Memory JDRuby allocates carries its size: every typed read/write through
//! such a pointer (or a pointer derived from it with `+`/`slice`) is
//! bounds-checked, use after `free` raises, and NULL dereference raises
//! `Native::NullPointerError` instead of crashing.
use crate::ty::*;
use crate::ty::{Int, Ty};
use crate::util::*;
use jdruby_runtime::*;

extern "C" {
    fn malloc(n: usize) -> *mut std::ffi::c_void;
    fn calloc(n: usize, s: usize) -> *mut std::ffi::c_void;
    fn free(p: *mut std::ffi::c_void);
    fn strlen(p: *const std::ffi::c_char) -> usize;
}

pub struct Alloc {
    pub len: usize,
    pub auto: bool,
    pub freed: bool,
}
pub struct PtrData {
    pub addr: usize,
    pub size: Option<usize>,
    /// Pointer this one was derived from (kept alive while we are).
    pub parent: Value,
    /// Set on pointers that own malloc'd memory.
    pub alloc: Option<Alloc>,
}
impl Payload for PtrData {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        v.visit_value(self.parent);
    }
}
impl Drop for PtrData {
    fn drop(&mut self) {
        if let Some(a) = &self.alloc {
            if a.auto && !a.freed {
                unsafe { free(self.addr as *mut _) };
                jdruby_gc::adjust_external(-(a.len as isize));
            }
        }
    }
}

pub fn pd(v: Value) -> Option<&'static mut PtrData> {
    typed::<PtrData>(v)
}
pub fn new_ptr(cls: Value, addr: usize, size: Option<usize>, parent: Value) -> Value {
    let cls = if cls.is_nil() { crate::st().ptr_cls } else { cls };
    typed_new(cls, Kind::Data, Box::new(PtrData { addr, size, parent, alloc: None }))
}
/// A `[:pointer, cls]` value read from C (callback argument, return, field): a Pointer
/// subclass wraps the address directly; any other class (a Native::Struct, an ffi
/// Struct/ManagedStruct, a class with its own #initialize(ptr)) is built with
/// `cls.new(pointer)`, as ffi's StructByReference#from_native does, so its
/// #initialize runs (it used to be a Data object of the struct class without @pointer).
pub fn box_typed(th: &mut Thread, cls: Value, addr: usize) -> R {
    let pc = crate::st().ptr_cls;
    if cls.is_nil() || cls == pc || call(th, cls, intern("<="), &[pc])?.truthy() {
        return Ok(new_ptr(cls, addr, None, Value::NIL));
    }
    let p = new_ptr(Value::NIL, addr, None, Value::NIL);
    call(th, cls, intern("new"), &[p])
}
pub fn alloc_ptr(cls: Value, n: usize, auto: bool, clear: bool) -> Value {
    let p = unsafe { if clear { calloc(n.max(1), 1) } else { malloc(n.max(1)) } } as *mut u8;
    jdruby_gc::adjust_external(n as isize);
    let v = new_ptr(cls, p as usize, Some(n), Value::NIL);
    pd(v).unwrap().alloc = Some(Alloc { len: n, auto, freed: false });
    v
}

fn freed(mut v: Value) -> bool {
    while let Some(d) = pd(v) {
        if let Some(a) = &d.alloc {
            return a.freed;
        }
        v = d.parent;
    }
    false
}

/// Checks an access of `n` bytes at byte offset `off`; returns the address.
pub fn check(th: &mut Thread, v: Value, off: i64, n: usize) -> R<usize> {
    let d = match pd(v) {
        Some(d) => d,
        None => return Err(th.type_error(format!("{} is not a Native::Pointer", class_name(obj_class(v))))),
    };
    if d.addr == 0 {
        return Err(th.raise(crate::st().null_err, "null pointer dereference"));
    }
    if freed(v) {
        return Err(th.raise(crate::st().free_err, format!("use of freed memory at 0x{:x}", d.addr)));
    }
    if let Some(sz) = d.size {
        if off < 0 || off as usize + n > sz {
            return Err(th.raise(
                crate::st().bounds_err,
                format!("access of {} bytes at offset {} is out of bounds of a {}-byte buffer", n, off, sz),
            ));
        }
    }
    Ok((d.addr as i64 + off) as usize)
}

pub unsafe fn read(th: &mut Thread, t: &Ty, a: usize) -> R {
    Ok(match t {
        Ty::Bool => Value::from_bool(*(a as *const u8) != 0),
        Ty::Int(i) => match i {
            Int::I8 => fix(*(a as *const i8) as i64),
            Int::U8 => fix(*(a as *const u8) as i64),
            Int::I16 => fix((a as *const i16).read_unaligned() as i64),
            Int::U16 => fix((a as *const u16).read_unaligned() as i64),
            Int::I32 => fix((a as *const i32).read_unaligned() as i64),
            Int::U32 => fix((a as *const u32).read_unaligned() as i64),
            Int::I64 => fix((a as *const i64).read_unaligned()),
            Int::U64 => int_from_i128((a as *const u64).read_unaligned() as i128),
        },
        Ty::Enum(e) => crate::enum_sym(th, *e, (a as *const i32).read_unaligned() as i64)?,
        Ty::F32 => float_new((a as *const f32).read_unaligned() as f64),
        Ty::F64 => float_new((a as *const f64).read_unaligned()),
        Ty::Ptr(c) => box_typed(th, *c, (a as *const usize).read_unaligned())?,
        Ty::Cb(_) | Ty::Buf => new_ptr(Value::NIL, (a as *const usize).read_unaligned(), None, Value::NIL),
        Ty::Str => {
            let p = (a as *const usize).read_unaligned() as *const u8;
            if p.is_null() {
                Value::NIL
            } else {
                str_new(std::slice::from_raw_parts(p, strlen(p as *const _)))
            }
        }
        Ty::Struct(_) | Ty::Void => return Err(th.type_error(format!("cannot read a {} directly", t.name()))),
    })
}

pub unsafe fn write(th: &mut Thread, t: &Ty, a: usize, v: Value) -> R<()> {
    match t {
        Ty::Bool => *(a as *mut u8) = v.truthy() as u8,
        Ty::Int(i) => {
            let x = crate::to_int(th, v, *i)?;
            match i.bits() {
                8 => *(a as *mut u8) = x as u8,
                16 => (a as *mut u16).write_unaligned(x as u16),
                32 => (a as *mut u32).write_unaligned(x as u32),
                _ => (a as *mut u64).write_unaligned(x as u64),
            }
        }
        Ty::Enum(e) => {
            let x = crate::enum_val(th, *e, v)?;
            (a as *mut i32).write_unaligned(x as i32)
        }
        Ty::F32 => (a as *mut f32).write_unaligned(expect_f64(th, v)? as f32),
        Ty::F64 => (a as *mut f64).write_unaligned(expect_f64(th, v)?),
        Ty::Ptr(_) | Ty::Cb(_) | Ty::Buf => {
            let p = crate::to_ptr(th, v)?;
            (a as *mut usize).write_unaligned(p)
        }
        Ty::Str => return Err(th.type_error("cannot store a :string; allocate it with Native.string and store the :pointer")),
        Ty::Struct(_) | Ty::Void => return Err(th.type_error(format!("cannot write a {} directly", t.name()))),
    }
    Ok(())
}

fn ty_arg(th: &mut Thread, v: Value) -> R<Ty> {
    parse(th, v)
}
fn me(v: Value) -> &'static mut PtrData {
    pd(v).expect("pointer")
}

// ---- Ruby methods ------------------------------------------------------------------
fn p_new(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let addr = if a.is_empty() { 0 } else { crate::to_ptr(th, a[0])? };
    let size = match a.get(1) {
        Some(v) if !v.is_nil() => Some(expect_int(th, *v)? as usize),
        _ => None,
    };
    let parent = if !a.is_empty() && (pd(a[0]).is_some() || is_string(a[0])) { a[0] } else { Value::NIL };
    Ok(new_ptr(s, addr, size, parent))
}
fn p_alloc(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, arg(a, 0))?;
    if n < 0 {
        return Err(th.arg_error("negative allocation size"));
    }
    Ok(alloc_ptr(s, n as usize, true, true))
}
fn p_addr(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(int_from_i128(me(s).addr as i128))
}
fn p_null(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(Value::from_bool(me(s).addr == 0))
}
fn p_size(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(match me(s).size {
        Some(n) => fix(n as i64),
        None => Value::NIL,
    })
}
fn p_plus(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, arg(a, 0))?;
    let d = me(s);
    let size = match d.size {
        Some(sz) => {
            if n < 0 || n as usize > sz {
                return Err(th.raise(crate::st().bounds_err, format!("offset {} is out of bounds of a {}-byte buffer", n, sz)));
            }
            Some(sz - n as usize)
        }
        None => None,
    };
    Ok(new_ptr(obj_class(s), (d.addr as i64 + n) as usize, size, s))
}
fn p_slice(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let off = expect_int(th, arg(a, 0))?;
    let len = expect_int(th, arg(a, 1))?;
    if len < 0 {
        return Err(th.arg_error("negative length"));
    }
    let d = me(s);
    if let Some(sz) = d.size {
        if off < 0 || (off + len) as usize > sz {
            return Err(th.raise(crate::st().bounds_err, format!("slice {}...{} is out of bounds of a {}-byte buffer", off, off + len, sz)));
        }
    }
    Ok(new_ptr(obj_class(s), (d.addr as i64 + off) as usize, Some(len as usize), s))
}
fn p_get(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let t = ty_arg(th, arg(a, 0))?;
    let off = if a.len() > 1 { expect_int(th, a[1])? } else { 0 };
    let addr = check(th, s, off, t.size())?;
    unsafe { read(th, &t, addr) }
}
fn p_put(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let t = ty_arg(th, arg(a, 0))?;
    let off = expect_int(th, arg(a, 1))?;
    let addr = check(th, s, off, t.size())?;
    check_frozen(th, s)?;
    unsafe { write(th, &t, addr, arg(a, 2))? };
    Ok(arg(a, 2))
}
fn p_get_array(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let t = ty_arg(th, arg(a, 0))?;
    let off = expect_int(th, arg(a, 1))?;
    let n = expect_int(th, arg(a, 2))?.max(0) as usize;
    let w = t.size();
    let base = check(th, s, off, w * n)?;
    let out = ary_new(vec![]);
    for i in 0..n {
        let x = unsafe { read(th, &t, base + i * w)? };
        ary_push(out, x);
    }
    Ok(out)
}
fn p_put_array(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let t = ty_arg(th, arg(a, 0))?;
    let off = expect_int(th, arg(a, 1))?;
    let xs = ary(arg(a, 2)).clone();
    let w = t.size();
    let base = check(th, s, off, w * xs.len())?;
    for (i, &x) in xs.iter().enumerate() {
        unsafe { write(th, &t, base + i * w, x)? };
    }
    Ok(s)
}
/// `get_bytes(off, len)`.
fn p_get_bytes(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let off = expect_int(th, arg(a, 0))?;
    let n = expect_int(th, arg(a, 1))?;
    if n < 0 {
        return Err(th.arg_error("negative length"));
    }
    let addr = check(th, s, off, n as usize)?;
    let v = str_from_vec(unsafe { std::slice::from_raw_parts(addr as *const u8, n as usize) }.to_vec(), ENC_BINARY);
    Ok(v)
}
fn p_put_bytes(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let off = expect_int(th, arg(a, 0))?;
    let src = arg(a, 1);
    if !is_string(src) {
        return Err(raise_conv(th, src, "String"));
    }
    let b = rstr(src).s.clone();
    let nul = a.get(2).map(|v| v.truthy()).unwrap_or(false);
    let addr = check(th, s, off, b.len() + nul as usize)?;
    unsafe {
        std::ptr::copy_nonoverlapping(b.as_ptr(), addr as *mut u8, b.len());
        if nul {
            *((addr + b.len()) as *mut u8) = 0;
        }
    }
    Ok(s)
}
/// `read_string(len = nil)`: C string at the address, or `len` bytes.
fn p_read_string(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let off = if a.len() > 1 { expect_int(th, a[1])? } else { 0 };
    match a.first() {
        Some(n) if !n.is_nil() => {
            let n = expect_int(th, *n)?;
            let addr = check(th, s, off, n.max(0) as usize)?;
            Ok(str_new(unsafe { std::slice::from_raw_parts(addr as *const u8, n.max(0) as usize) }))
        }
        _ => {
            let addr = check(th, s, off, 0)?;
            let d = me(s);
            let max = d.size.map(|z| z - off as usize);
            let mut n = 0usize;
            unsafe {
                loop {
                    if let Some(m) = max {
                        if n >= m {
                            return Err(th.raise(crate::st().bounds_err, "unterminated string: no NUL inside the buffer"));
                        }
                    }
                    if *((addr + n) as *const u8) == 0 {
                        break;
                    }
                    n += 1;
                }
                Ok(str_new(std::slice::from_raw_parts(addr as *const u8, n)))
            }
        }
    }
}
fn p_free(th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = me(s);
    match &mut d.alloc {
        Some(a) if a.freed => Err(th.raise(crate::st().free_err, format!("double free of 0x{:x}", d.addr))),
        Some(a) => {
            a.freed = true;
            unsafe { free(d.addr as *mut _) };
            jdruby_gc::adjust_external(-(a.len as isize));
            Ok(Value::NIL)
        }
        None if d.addr == 0 => Ok(Value::NIL),
        None => {
            // foreign memory (e.g. returned by a C function): plain free(3)
            unsafe { free(d.addr as *mut _) };
            d.alloc = Some(Alloc { len: 0, auto: false, freed: true });
            Ok(Value::NIL)
        }
    }
}
fn p_freed(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(Value::from_bool(freed(s)))
}
fn p_set_auto(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let d = me(s);
    let on = arg(a, 0).truthy();
    match &mut d.alloc {
        Some(al) => al.auto = on,
        None if on && d.addr != 0 => d.alloc = Some(Alloc { len: d.size.unwrap_or(0), auto: true, freed: false }),
        None => {}
    }
    Ok(arg(a, 0))
}
fn p_auto(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(Value::from_bool(matches!(&me(s).alloc, Some(a) if a.auto)))
}
fn p_eq(_th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    Ok(Value::from_bool(match pd(arg(a, 0)) {
        Some(o) => o.addr == me(s).addr,
        None => arg(a, 0).is_nil() && me(s).addr == 0,
    }))
}
fn p_hash(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(fix((me(s).addr >> 1) as i64))
}
fn p_inspect(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = me(s);
    let sz = match d.size {
        Some(n) => format!(" size={}", n),
        None => String::new(),
    };
    Ok(str_from(format!("#<{} address=0x{:016x}{}>", class_name(obj_class(s)), d.addr, sz)))
}
fn p_to_ptr(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(s)
}
fn p_set_size(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let d = me(s);
    if d.alloc.as_ref().map(|x| x.len > 0).unwrap_or(false) {
        return Err(th.raise(crate::st().bounds_err, "cannot resize the bounds of memory allocated by JDRuby"));
    }
    d.size = if arg(a, 0).is_nil() { None } else { Some(expect_int(th, arg(a, 0))? as usize) };
    Ok(arg(a, 0))
}

pub fn init(c: Value) {
    def_s(c, "new", -1, p_new);
    def_s(c, "alloc", 1, p_alloc);
    for n in ["address", "to_i", "to_int"] {
        def(c, n, 0, p_addr);
    }
    def(c, "null?", 0, p_null);
    def(c, "size", 0, p_size);
    def(c, "size=", 1, p_set_size);
    def(c, "+", 1, p_plus);
    def(c, "slice", 2, p_slice);
    def(c, "get", -2, p_get);
    def(c, "put", 3, p_put);
    def(c, "get_array", 3, p_get_array);
    def(c, "put_array", 3, p_put_array);
    def(c, "get_bytes", 2, p_get_bytes);
    def(c, "put_bytes", -3, p_put_bytes);
    def(c, "read_string", -1, p_read_string);
    def(c, "free", 0, p_free);
    def(c, "freed?", 0, p_freed);
    def(c, "autorelease=", 1, p_set_auto);
    def(c, "autorelease?", 0, p_auto);
    def(c, "==", 1, p_eq);
    def(c, "eql?", 1, p_eq);
    def(c, "hash", 0, p_hash);
    def(c, "inspect", 0, p_inspect);
    def(c, "to_ptr", 0, p_to_ptr);
}
