//! Native interop: call C and LLVM-compiled code directly from Ruby.
//!
//! * `Native.lib` / `Native::Library` bind C functions; each signature gets a
//!   specialised LLVM thunk (see `thunk`) installed directly as the method
//!   body, so a call costs one compiled-method dispatch plus inline unboxing.
//! * `Native::Pointer` (bounds/NULL/use-after-free checked), `Native::Struct`
//!   and unions with C layout, callbacks (Procs as C function pointers).
//! * `Native.compile_c` / `load_bitcode` / `load_ll` load LLVM modules into
//!   the same JIT; `Native.header` binds a C header automatically.
//! * `require "fiddle"` and `require "ffi"` are shims over the same machinery.
//! * Native access is a capability: see `Policy`.
#![allow(clippy::missing_safety_doc)]

pub mod clang;
pub mod generic;
pub mod jit;
pub mod ptr;
pub mod thunk;
pub mod ty;

use jdruby_abi::ThreadHead;
use jdruby_runtime::*;
use std::collections::HashMap;
use std::rc::Rc;
use ty::*;
use ty::{Int, Ty};

pub mod util {
    use jdruby_runtime::*;
    pub fn arg(a: &[Value], i: usize) -> Value {
        a.get(i).copied().unwrap_or(Value::NIL)
    }
    pub fn fix(i: i64) -> Value {
        int_from_i64(i)
    }
    pub fn rs(v: Value) -> String {
        String::from_utf8_lossy(&rstr(v).s).into_owned()
    }
}
use util::*;

/// Boot options (CLI `--native=allow|deny`, `--allow-native=a,b`).
#[derive(Default, Clone)]
pub struct Options {
    pub policy: String,
    pub allow: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Allow,
    Deny,
    List,
}
pub struct Policy {
    pub mode: Mode,
    pub list: Vec<String>,
    pub log: Vec<String>,
}
/// `libz.so.1` / `/usr/lib/libz.so` / `z` -> `z`.
pub fn short_name(n: &str) -> String {
    let b = n.rsplit('/').next().unwrap_or(n);
    let b = b.strip_prefix("lib").unwrap_or(b);
    let b = match b.find(".so") {
        Some(i) => &b[..i],
        None => b.split('.').next().unwrap_or(b),
    };
    b.to_string()
}

pub struct St {
    pub native: Value,
    pub ptr_cls: Value,
    pub fn_cls: Value,
    pub cb_cls: Value,
    pub struct_cls: Value,
    pub enum_cls: Value,
    pub err: Value,
    pub null_err: Value,
    pub bounds_err: Value,
    pub free_err: Value,
    pub policy_err: Value,
    pub sym_err: Value,
    pub load_err: Value,
    pub compile_err: Value,
    pub layouts: HashMap<u64, Rc<Layout>>,
    pub cb_sigs: Vec<Rc<Sig>>,
    pub cb_cache: HashMap<(u64, usize), usize>,
    pub jit: Option<jit::Jit>,
    pub policy: Policy,
    /// holder[0] = exception raised inside a callback, re-raised after the C call.
    pub holder: Value,
    pub tmp_n: usize,
}
static mut ST: Option<St> = None;
pub fn st() -> &'static mut St {
    unsafe { (*std::ptr::addr_of_mut!(ST)).as_mut().expect("jdruby-native not initialised") }
}
pub fn cb_sig(s: Sig) -> usize {
    let st = st();
    st.cb_sigs.push(Rc::new(s));
    st.cb_sigs.len() - 1
}
fn jit(th: &mut Thread) -> R<&'static mut jit::Jit> {
    let st = st();
    if st.jit.is_none() {
        match jit::Jit::new() {
            Ok(j) => st.jit = Some(j),
            Err(e) => return Err(th.raise(st.compile_err, format!("cannot start the LLVM JIT: {e}"))),
        }
    }
    Ok(st.jit.as_mut().unwrap())
}

// ---- policy --------------------------------------------------------------------------
pub fn check_policy(th: &mut Thread, what: &str) -> R<()> {
    let p = &mut st().policy;
    let ok = match p.mode {
        Mode::Allow => true,
        Mode::Deny => false,
        Mode::List => p.list.iter().any(|x| x == what || x == "*"),
    };
    if !ok {
        let why = match p.mode {
            Mode::Deny => "native access is disabled (--native=deny)".to_string(),
            _ => format!("'{}' is not in the native allow list ({})", what, p.list.join(",")),
        };
        return Err(th.raise(st().policy_err, format!("native access to '{}' denied: {}", what, why)));
    }
    p.log.push(what.to_string());
    Ok(())
}

// ---- conversions ----------------------------------------------------------------------
pub fn to_int(th: &mut Thread, v: Value, t: Int) -> R<i64> {
    let iv = if is_integer(v) { v } else { expect_integer(th, v)? };
    let n: i128 = if iv.is_fixnum() {
        iv.as_fixnum() as i128
    } else {
        match i128::try_from(&big_of(iv)) {
            Ok(n) => n,
            Err(_) => i128::MAX,
        }
    };
    let (lo, hi) = t.range();
    if n < lo || n > hi {
        let s = int_to_s(iv, 10);
        let w = if n < lo { "small" } else { "big" };
        return Err(th.range_error(format!("integer {} too {} to convert to '{}'", s, w, t.c_name())));
    }
    Ok(n as i64)
}
pub fn to_ptr(th: &mut Thread, v: Value) -> R<usize> {
    if v.is_nil() {
        return Ok(0);
    }
    if let Some(d) = ptr::pd(v) {
        if d.addr != 0 && ptr::check(th, v, 0, 0).is_err() {
            return Err(Exc);
        }
        return Ok(d.addr);
    }
    if let Some(f) = typed::<FnData>(v) {
        return Ok(f.addr);
    }
    if v.is_fixnum() || is_bignum(v) {
        return Ok(to_int(th, v, Int::U64)? as usize);
    }
    if is_string(v) {
        let s = &mut rstr(v).s;
        s.reserve(1);
        unsafe { *s.as_mut_ptr().add(s.len()) = 0 };
        return Ok(s.as_ptr() as usize);
    }
    if is_proc(v) {
        return Err(th.type_error("a Proc is passed as a C function pointer only to a callback(...) parameter; use Native.callback"));
    }
    if call(th, v, intern("respond_to?"), &[intern("to_ptr")])?.truthy() {
        let p = call(th, v, intern("to_ptr"), &[])?;
        if p != v {
            return to_ptr(th, p);
        }
    }
    Err(th.type_error(format!("no implicit conversion of {} into Native::Pointer", class_name(obj_class(v)))))
}
pub fn enum_val(th: &mut Thread, e: Value, v: Value) -> R<i64> {
    if is_integer(v) {
        return to_int(th, v, Int::I32);
    }
    let r = call(th, e, intern("[]"), &[v])?;
    if r.is_nil() {
        let d = inspect_str(th, v)?;
        return Err(th.arg_error(format!("invalid enum value {}", d)));
    }
    to_int(th, r, Int::I32)
}
pub fn enum_sym(th: &mut Thread, e: Value, i: i64) -> R {
    call(th, e, intern("symbol"), &[fix(i)])
}

// ---- thunk helpers (called from generated code) ------------------------------------------
static mut ERRNO: i32 = 0;
static mut CB_FLAG: i32 = 0;
static mut ZERO: [u64; 64] = [0; 64];
extern "C" {
    fn __errno_location() -> *mut i32;
    fn dlopen(f: *const std::ffi::c_char, flags: i32) -> *mut std::ffi::c_void;
    fn dlsym(h: *mut std::ffi::c_void, n: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    fn dlerror() -> *const std::ffi::c_char;
}

macro_rules! guard {
    ($th:ident, $err:ident, $dflt:expr, $body:expr) => {{
        if *$err != 0 {
            return $dflt;
        }
        let $th = Thread::from_head($th);
        match in_rust($th, |$th| $body) {
            Ok(x) => x,
            Err(_) => {
                *$err = 1;
                $dflt
            }
        }
    }};
}
unsafe extern "C" fn h_arg_int(th: *mut ThreadHead, v: Value, code: i64, err: *mut i32) -> i64 {
    guard!(th, err, 0, to_int(th, v, Int::from_code(code)))
}
unsafe extern "C" fn h_arg_enum(th: *mut ThreadHead, v: Value, e: Value, err: *mut i32) -> i64 {
    guard!(th, err, 0, enum_val(th, e, v))
}
unsafe extern "C" fn h_arg_f64(th: *mut ThreadHead, v: Value, err: *mut i32) -> f64 {
    guard!(th, err, 0.0, expect_f64(th, v))
}
unsafe extern "C" fn h_arg_ptr(th: *mut ThreadHead, v: Value, err: *mut i32) -> usize {
    if *err == 0 {
        if v.is_nil() {
            return 0;
        }
        if let Some(d) = ptr::pd(v) {
            if d.parent.is_nil() && d.alloc.as_ref().map(|a| !a.freed).unwrap_or(true) {
                return d.addr;
            }
        }
    }
    guard!(th, err, 0, to_ptr(th, v))
}
unsafe extern "C" fn h_arg_str(th: *mut ThreadHead, v: Value, err: *mut i32) -> usize {
    if *err == 0 && is_string(v) {
        let s = &mut rstr(v).s;
        if !s.contains(&0) {
            s.reserve(1);
            *s.as_mut_ptr().add(s.len()) = 0;
            return s.as_ptr() as usize;
        }
    }
    guard!(th, err, 0, {
        if is_string(v) {
            if rstr(v).s.contains(&0) {
                Err(th.arg_error("string contains null byte"))
            } else {
                to_ptr(th, v)
            }
        } else if v.is_nil() || ptr::pd(v).is_some() {
            to_ptr(th, v)
        } else {
            Err(raise_conv(th, v, "String"))
        }
    })
}
unsafe extern "C" fn h_arg_buf(th: *mut ThreadHead, v: Value, err: *mut i32) -> usize {
    guard!(th, err, 0, {
        if is_string(v) {
            check_frozen(th, v).and_then(|_| to_ptr(th, v))
        } else {
            to_ptr(th, v)
        }
    })
}
unsafe extern "C" fn h_arg_cb(th: *mut ThreadHead, v: Value, sig: i64, err: *mut i32) -> usize {
    guard!(th, err, 0, {
        let mut p = v;
        if !is_proc(p) && obj_class(p) == vm().c.method {
            p = call(th, p, intern("to_proc"), &[])?;
        }
        if is_proc(p) {
            callback_for(th, p, sig as usize)
        } else if v.is_nil() || ptr::pd(v).is_some() || typed::<FnData>(v).is_some() {
            to_ptr(th, v)
        } else {
            Err(th.type_error(format!("wrong argument type {} (expected a Proc or Native::Callback for a callback parameter)", class_name(obj_class(v)))))
        }
    })
}
unsafe extern "C" fn h_arg_struct(th: *mut ThreadHead, v: Value, cls: Value, size: i64, err: *mut i32) -> usize {
    let z = std::ptr::addr_of_mut!(ZERO) as usize;
    guard!(th, err, z, {
        if !call(th, v, intern("is_a?"), &[cls])?.truthy() {
            Err(th.type_error(format!("wrong argument type {} (expected {})", class_name(obj_class(v)), class_name(cls))))
        } else {
            let p = call(th, v, intern("to_ptr"), &[])?;
            ptr::check(th, p, 0, size as usize)
        }
    })
}
unsafe extern "C" fn h_box_int(x: i64, signed: i64) -> Value {
    if signed != 0 {
        int_from_i64(x)
    } else {
        int_from_i128(x as u64 as i128)
    }
}
unsafe extern "C" fn h_box_f64(d: f64) -> Value {
    float_new(d)
}
unsafe extern "C" fn h_box_enum(th: *mut ThreadHead, x: i64, e: Value) -> Value {
    let th = Thread::from_head(th);
    in_rust(th, |th| enum_sym(th, e, x)).unwrap_or(fix(x))
}
unsafe extern "C" fn h_box_ptr(th: *mut ThreadHead, p: usize, cls: Value) -> Value {
    if cls.is_nil() {
        return ptr::new_ptr(cls, p, None, Value::NIL);
    }
    let th = Thread::from_head(th);
    unr(in_rust(th, |th| ptr::box_typed(th, cls, p)))
}
unsafe extern "C" fn h_box_str(_th: *mut ThreadHead, p: *const u8) -> Value {
    if p.is_null() {
        return Value::NIL;
    }
    let n = (0..).take_while(|&i| *p.add(i) != 0).count();
    str_new(std::slice::from_raw_parts(p, n))
}
unsafe extern "C" fn h_box_struct(th: *mut ThreadHead, cls: Value, p: *const u8, size: i64) -> Value {
    let th = Thread::from_head(th);
    let m = ptr::alloc_ptr(Value::NIL, size as usize, true, false);
    std::ptr::copy_nonoverlapping(p, ptr::pd(m).unwrap().addr as *mut u8, size as usize);
    unr(in_rust(th, |th| call(th, cls, intern("new"), &[m])))
}
unsafe extern "C" fn h_arity(th: *mut ThreadHead, argc: i64, n: i64) -> Value {
    let th = Thread::from_head(th);
    let _ = raise_argc(th, argc as usize, n as usize, n as isize);
    Value::UNDEF
}
unsafe extern "C" fn h_block_enter(th: *mut ThreadHead) {
    foreign::note_vm_thread();
    jdruby_gc::blocking_enter(th);
    // a blocking call made inside a borrowed callback keeps the VM borrowed
    if !foreign::is_foreign() {
        foreign::vm_release();
    }
}
unsafe extern "C" fn h_block_leave(th: *mut ThreadHead) {
    if !foreign::is_foreign() {
        foreign::vm_reacquire();
    }
    jdruby_gc::blocking_leave(th)
}

/// Callbacks arriving on a thread JDRuby does not know (compat4; libvips SourceCustom /
/// TargetCustom run their Ruby callbacks from a worker thread). The VM belongs to one OS
/// thread. While it is inside a `blocking: true` native call it does not touch the VM
/// (GC blocking region, `vm_release`): a foreign callback then borrows the VM (state
/// FREE -> BORROWED), registers its OS thread with the GC for the duration, runs the
/// callback on the VM's Thread (frames pushed on top of the blocked call's, as for a
/// same-thread callback) and hands the VM back; the VM thread, returning from C, waits
/// until no callback holds it (`vm_reacquire`). A foreign callback while the VM runs Ruby
/// code waits until the VM enters a blocking call (CRuby: the callback waits for the GVL).
/// Green-thread preemption is off inside a borrowed callback (the coroutine stacks belong
/// to the VM thread).
pub mod foreign {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Condvar, Mutex, OnceLock};
    const RUBY: u8 = 0;
    const FREE: u8 = 1;
    const BORROWED: u8 = 2;
    static STATE: AtomicU8 = AtomicU8::new(RUBY);
    static MX: Mutex<()> = Mutex::new(());
    static CV: Condvar = Condvar::new();
    static VM_TID: OnceLock<std::thread::ThreadId> = OnceLock::new();
    pub fn note_vm_thread() {
        VM_TID.get_or_init(|| std::thread::current().id());
    }
    /// True on an OS thread other than the VM's.
    pub fn is_foreign() -> bool {
        VM_TID.get().is_some_and(|t| *t != std::thread::current().id())
    }
    pub fn vm_release() {
        let _g = MX.lock().unwrap_or_else(|e| e.into_inner());
        STATE.store(FREE, Ordering::SeqCst);
        CV.notify_all();
    }
    pub fn vm_reacquire() {
        let mut g = MX.lock().unwrap_or_else(|e| e.into_inner());
        while STATE.compare_exchange(FREE, RUBY, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            g = CV.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
    /// Preemption flag saved by `enter` (callbacks holding the VM are serialized by STATE).
    static PREV_PREEMPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// Split form of [`with_vm`] for the LLVM reverse thunks (compat7): called first thing
    /// in the thunk; on a foreign thread it borrows the VM and registers this thread's stack
    /// up to `top` (above the thunk's argument slots) with the GC. Returns whether
    /// [`leave`] must give the VM back.
    pub fn enter(top: *const u8) -> bool {
        if !is_foreign() {
            return false;
        }
        {
            let mut g = MX.lock().unwrap_or_else(|e| e.into_inner());
            while STATE.compare_exchange(FREE, BORROWED, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                g = CV.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        }
        let th = jdruby_runtime::main_thread().head_ptr();
        unsafe { jdruby_gc::register_thread(th, top) };
        let prev = jdruby_runtime::PREEMPT_OFF.swap(true, Ordering::SeqCst);
        PREV_PREEMPT.store(prev, Ordering::SeqCst);
        true
    }
    pub fn leave(entered: bool) {
        if !entered {
            return;
        }
        jdruby_runtime::PREEMPT_OFF.store(PREV_PREEMPT.load(Ordering::SeqCst), Ordering::SeqCst);
        let th = jdruby_runtime::main_thread().head_ptr();
        unsafe { jdruby_gc::unregister_thread(th) };
        let _g = MX.lock().unwrap_or_else(|e| e.into_inner());
        STATE.store(FREE, Ordering::SeqCst);
        CV.notify_all();
    }
    /// Run `f` with the VM borrowed by this (foreign) thread.
    pub fn with_vm<T>(f: impl FnOnce() -> T) -> T {
        {
            let mut g = MX.lock().unwrap_or_else(|e| e.into_inner());
            while STATE.compare_exchange(FREE, BORROWED, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                g = CV.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        }
        let th = jdruby_runtime::main_thread().head_ptr();
        let base = 0u8;
        unsafe { jdruby_gc::register_thread(th, (&base as *const u8).wrapping_add(64)) };
        let prev = jdruby_runtime::PREEMPT_OFF.swap(true, Ordering::SeqCst);
        let r = std::hint::black_box(f)();
        jdruby_runtime::PREEMPT_OFF.store(prev, Ordering::SeqCst);
        unsafe { jdruby_gc::unregister_thread(th) };
        let _g = MX.lock().unwrap_or_else(|e| e.into_inner());
        STATE.store(FREE, Ordering::SeqCst);
        CV.notify_all();
        r
    }
}
unsafe extern "C" fn h_cur_thread() -> *mut ThreadHead {
    main_thread().head_ptr()
}
unsafe fn save_cb_exc(th: &mut Thread) {
    if CB_FLAG == 0 {
        CB_FLAG = 1;
        let e = th.head.pending;
        ary(st().holder)[0] = e;
    }
}
unsafe extern "C" fn h_cb_call(th: *mut ThreadHead, p: Value, argc: i64, argv: *const Value) -> Value {
    if CB_FLAG != 0 {
        return Value::fixnum(0);
    }
    let th = Thread::from_head(th);
    let args = std::slice::from_raw_parts(argv, argc as usize);
    match in_rust(th, |th| call_proc(th, p, args, Value::NIL)) {
        Ok(v) => v,
        Err(_) => {
            save_cb_exc(th);
            Value::fixnum(0)
        }
    }
}
/// LLVM reverse thunk prologue: borrow the VM when called from a foreign OS thread
/// (`top` = the end of the thunk's argument slots, the top of the GC-scanned range).
unsafe extern "C" fn h_cb_enter(top: *const u8) -> i32 {
    foreign::enter(top.wrapping_add(256)) as i32
}
unsafe extern "C" fn h_cb_leave(entered: i32) {
    foreign::leave(entered != 0)
}
unsafe extern "C" fn h_cb_error(th: *mut ThreadHead) {
    save_cb_exc(Thread::from_head(th));
}
unsafe extern "C" fn h_cb_reraise(th: *mut ThreadHead) -> Value {
    let th = Thread::from_head(th);
    CB_FLAG = 0;
    let h = ary(st().holder);
    th.head.pending = h[0];
    h[0] = Value::NIL;
    Value::UNDEF
}

pub struct Helpers {
    pub arg_int: usize,
    pub arg_enum: usize,
    pub arg_f64: usize,
    pub arg_ptr: usize,
    pub arg_str: usize,
    pub arg_buf: usize,
    pub arg_cb: usize,
    pub arg_struct: usize,
    pub box_int: usize,
    pub box_f64: usize,
    pub box_enum: usize,
    pub box_ptr: usize,
    pub box_str: usize,
    pub box_struct: usize,
    pub arity: usize,
    pub block_enter: usize,
    pub block_leave: usize,
    pub errno_loc: usize,
    pub errno_save: usize,
    pub cb_flag: usize,
    pub cb_reraise: usize,
    pub cur_thread: usize,
    pub cb_call: usize,
    pub cb_error: usize,
    pub cb_enter: usize,
    pub cb_leave: usize,
}
pub fn helpers() -> Helpers {
    Helpers {
        arg_int: h_arg_int as *const () as usize,
        arg_enum: h_arg_enum as *const () as usize,
        arg_f64: h_arg_f64 as *const () as usize,
        arg_ptr: h_arg_ptr as *const () as usize,
        arg_str: h_arg_str as *const () as usize,
        arg_buf: h_arg_buf as *const () as usize,
        arg_cb: h_arg_cb as *const () as usize,
        arg_struct: h_arg_struct as *const () as usize,
        box_int: h_box_int as *const () as usize,
        box_f64: h_box_f64 as *const () as usize,
        box_enum: h_box_enum as *const () as usize,
        box_ptr: h_box_ptr as *const () as usize,
        box_str: h_box_str as *const () as usize,
        box_struct: h_box_struct as *const () as usize,
        arity: h_arity as *const () as usize,
        block_enter: h_block_enter as *const () as usize,
        block_leave: h_block_leave as *const () as usize,
        errno_loc: __errno_location as *const () as usize,
        errno_save: std::ptr::addr_of_mut!(ERRNO) as usize,
        cb_flag: std::ptr::addr_of_mut!(CB_FLAG) as usize,
        cb_reraise: h_cb_reraise as *const () as usize,
        cur_thread: h_cur_thread as *const () as usize,
        cb_call: h_cb_call as *const () as usize,
        cb_error: h_cb_error as *const () as usize,
        cb_enter: h_cb_enter as *const () as usize,
        cb_leave: h_cb_leave as *const () as usize,
    }
}

// ---- functions -----------------------------------------------------------------------------
pub struct FnData {
    pub addr: usize,
    pub sig: Rc<Sig>,
    /// Forward thunk (0 for variadic functions: one thunk per vararg type list).
    pub thunk: usize,
    pub name: String,
    pub va: HashMap<String, usize>,
}
impl Payload for FnData {}

fn compile_fwd(th: &mut Thread, sig: &Sig, addr: usize) -> R<usize> {
    let j = jit(th)?;
    j.n += 1;
    let name = format!("jdn_f{}", j.n);
    let ir = thunk::forward(&name, sig, addr);
    if std::env::var_os("JDRUBY_NATIVE_DUMP").is_some() {
        eprintln!("{ir}");
    }
    match j.compile(&ir, &[name]) {
        Ok(a) => Ok(a[0]),
        Err(e) => Err(th.raise(st().compile_err, e)),
    }
}
fn callback_for(th: &mut Thread, p: Value, sig: usize) -> R<usize> {
    if let Some(&a) = st().cb_cache.get(&(p.0, sig)) {
        return Ok(a);
    }
    // register-only signatures: a prebuilt trampoline, no LLVM (generic.rs)
    if let Some(a) = generic::callback(p, sig) {
        add_root(p);
        st().cb_cache.insert((p.0, sig), a);
        return Ok(a);
    }
    let s = st().cb_sigs[sig].clone();
    let j = jit(th)?;
    j.n += 1;
    let name = format!("jdn_cb{}", j.n);
    let ir = thunk::reverse(&name, &s, p);
    if std::env::var_os("JDRUBY_NATIVE_DUMP").is_some() {
        eprintln!("{ir}");
    }
    let a = match j.compile(&ir, &[name]) {
        Ok(a) => a[0],
        Err(e) => return Err(th.raise(st().compile_err, e)),
    };
    add_root(p);
    st().cb_cache.insert((p.0, sig), a);
    Ok(a)
}

fn parse_sig(th: &mut Thread, args: Value, ret: Value, blocking: bool) -> R<Sig> {
    if !is_array(args) {
        return Err(th.type_error("argument types must be an Array"));
    }
    let mut v = vec![];
    let mut nfixed = None;
    let items = ary(args).clone();
    for (i, &t) in items.iter().enumerate() {
        if varargs_marker(t) {
            if i + 1 != items.len() {
                return Err(th.arg_error(":varargs must be the last argument type"));
            }
            nfixed = Some(i);
            break;
        }
        let ty = parse(th, t)?;
        if matches!(ty, Ty::Void) {
            return Err(th.arg_error("void is not a valid argument type"));
        }
        v.push(ty);
    }
    let rt = parse(th, ret)?;
    if matches!(rt, Ty::Buf) {
        return Err(th.arg_error(":buffer is not a valid return type"));
    }
    Ok(Sig { args: v, ret: rt, nfixed, blocking })
}

fn def_jd(cls: Value, name: Value, f: usize, arity: i32, visi: Visi, func: Value) {
    let me = me_new(cls, name, MeKind::Compiled, visi);
    let m = rme(me);
    m.func = unsafe { std::mem::transmute::<usize, jdruby_abi::JdFn>(f) };
    m.arity = arity;
    // generic::gen_call finds its Native::Function here (data = the ME)
    m.extra = func;
    wb(me, func);
    add_method(cls, name, me);
}

/// `Native.__fn(addr, args, ret, blocking, name)` -> Native::Function
fn n_fn(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let addr = to_ptr(th, arg(a, 0))?;
    if addr == 0 {
        return Err(th.raise(st().null_err, "cannot bind a function at address 0"));
    }
    let sig = parse_sig(th, arg(a, 1), arg(a, 2), arg(a, 3).truthy())?;
    let name = if is_string(arg(a, 4)) || obj_class(arg(a, 4)) == vm().c.symbol { to_s_string(th, arg(a, 4))? } else { format!("0x{:x}", addr) };
    let thunk = if generic::eligible(&sig) {
        generic::gen_call as *const () as usize
    } else if sig.nfixed.is_none() {
        compile_fwd(th, &sig, addr)?
    } else {
        0
    };
    let n = sig.args.len() as i32;
    let f = typed_new(st().fn_cls, Kind::Data, Box::new(FnData { addr, sig: Rc::new(sig), thunk, name, va: HashMap::new() }));
    if thunk != 0 {
        let sc = singleton_class(th, f)?;
        def_jd(sc, intern("call"), thunk, n, Visi::Public, f);
    }
    Ok(f)
}
/// `Native.__attach(target, name, fn, module_function)` -> true, or false for variadics.
fn n_attach(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let target = arg(a, 0);
    let name = intern(&to_s_string(th, arg(a, 1))?);
    let fd = match typed::<FnData>(arg(a, 2)) {
        Some(d) => d,
        None => return Err(th.type_error("expected a Native::Function")),
    };
    if fd.thunk == 0 {
        return Ok(Value::FALSE);
    }
    let n = fd.sig.args.len() as i32;
    let sc = singleton_class(th, target)?;
    def_jd(sc, name, fd.thunk, n, Visi::Public, arg(a, 2));
    if arg(a, 3).truthy() && is_module(target) {
        def_jd(target, name, fd.thunk, n, Visi::Private, arg(a, 2));
    }
    Ok(Value::TRUE)
}
fn fd(v: Value) -> &'static mut FnData {
    typed::<FnData>(v).expect("function")
}
/// Variadic call: fixed arguments, then (type, value) pairs or bare values
/// whose C type is inferred (Integer -> long, Float -> double, String ->
/// char*, nil/Pointer -> void*).
fn f_call_va(th: &mut Thread, s: Value, a: &[Value], _b: Value) -> R {
    let d = fd(s);
    let nf = match d.sig.nfixed {
        Some(n) => n,
        None => {
            return chk(in_compiled(th, |th| unsafe {
                std::mem::transmute::<usize, jdruby_abi::JdFn>(d.thunk)(th.head_ptr(), s, a.len(), a.as_ptr(), Value::NIL, Value::NIL)
            }))
        }
    };
    if a.len() < nf {
        return Err(raise_argc(th, a.len(), nf, -1));
    }
    let mut tys: Vec<Ty> = vec![];
    let mut vals: Vec<Value> = a[..nf].to_vec();
    let mut key = String::new();
    let mut i = nf;
    while i < a.len() {
        let v = a[i];
        let explicit = i + 1 < a.len()
            && ((obj_class(v) == vm().c.symbol && prim(sym_str(v)).is_some())
                || (is_array(v) && ary(v).first().map(|&x| obj_class(x) == vm().c.symbol && sym_str(x) == "pointer").unwrap_or(false))
                || (is_class(v) && call(th, v, intern("<="), &[st().struct_cls])?.truthy()));
        let t = if explicit {
            i += 1;
            parse(th, v)?
        } else if v.is_fixnum() || is_bignum(v) {
            Ty::Int(Int::I64)
        } else if is_float(v) {
            Ty::F64
        } else if is_string(v) {
            Ty::Str
        } else if v.is_nil() || ptr::pd(v).is_some() {
            Ty::Ptr(Value::NIL)
        } else if v == Value::TRUE || v == Value::FALSE {
            Ty::Bool
        } else {
            let c = class_name(obj_class(v));
            return Err(th.type_error(format!("cannot pass a {} as a variadic argument; give its type: :int, value", c)));
        };
        key.push_str(&t.name());
        key.push(',');
        tys.push(t);
        vals.push(a[i]);
        i += 1;
    }
    let thunk = match d.va.get(&key) {
        Some(&t) => t,
        None => {
            let mut args = d.sig.args.clone();
            args.extend(tys);
            let sig = Sig { args, ret: d.sig.ret.clone(), nfixed: Some(nf), blocking: d.sig.blocking };
            let t = compile_fwd(th, &sig, d.addr)?;
            d.va.insert(key, t);
            t
        }
    };
    chk(in_compiled(th, |th| unsafe {
        std::mem::transmute::<usize, jdruby_abi::JdFn>(thunk)(th.head_ptr(), s, vals.len(), vals.as_ptr(), Value::NIL, Value::NIL)
    }))
}
fn f_addr(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(int_from_i128(fd(s).addr as i128))
}
fn f_arity(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = fd(s);
    Ok(fix(match d.sig.nfixed {
        Some(n) => -(n as i64) - 1,
        None => d.sig.args.len() as i64,
    }))
}
fn f_inspect(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    let d = fd(s);
    let mut a: Vec<String> = d.sig.args.iter().map(|t| t.name()).collect();
    if d.sig.nfixed.is_some() {
        a.push("...".into());
    }
    Ok(str_from(format!("#<Native::Function {} ({}) -> {}>", d.name, a.join(", "), d.sig.ret.name())))
}
fn f_name(_th: &mut Thread, s: Value, _a: &[Value], _b: Value) -> R {
    Ok(str_from(&fd(s).name))
}

/// `Native.__callback(args, ret, proc)` -> Native::Callback (a Pointer)
fn n_callback(th: &mut Thread, _s: Value, a: &[Value], b: Value) -> R {
    let p = if is_proc(arg(a, 2)) { arg(a, 2) } else { b };
    if !is_proc(p) {
        return Err(th.arg_error("Native.callback needs a block or a Proc"));
    }
    let t = ary_new(vec![intern("callback"), arg(a, 0), arg(a, 1)]);
    let sig = match parse(th, t)? {
        Ty::Cb(i) => i,
        _ => unreachable!(),
    };
    let addr = callback_for(th, p, sig)?;
    let v = ptr::new_ptr(st().cb_cls, addr, None, Value::NIL);
    ivar_set(th, v, intern("@proc"), p)?;
    Ok(v)
}

// ---- libraries -------------------------------------------------------------------------
fn lib_candidates(n: &str) -> Vec<String> {
    let mut c = vec![];
    if n.contains('/') || n.contains(".so") {
        c.push(n.to_string());
        return c;
    }
    match n {
        "c" => c.push("libc.so.6".into()),
        "m" => c.push("libm.so.6".into()),
        "dl" => c.push("libdl.so.2".into()),
        "pthread" => c.push("libpthread.so.0".into()),
        _ => {}
    }
    c.push(format!("lib{n}.so"));
    for d in ["/lib/x86_64-linux-gnu", "/usr/lib/x86_64-linux-gnu", "/usr/lib64", "/usr/lib", "/lib", "/usr/local/lib", "/lib/aarch64-linux-gnu", "/usr/lib/aarch64-linux-gnu"] {
        if let Ok(rd) = std::fs::read_dir(d) {
            let mut v: Vec<String> = rd
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|f| f.starts_with(&format!("lib{n}.so.")))
                .collect();
            v.sort();
            for f in v {
                c.push(format!("{d}/{f}"));
            }
        }
    }
    c.push(n.to_string());
    c
}
/// `Native.__dlopen(name_or_nil)` -> [handle, path]
fn n_dlopen(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let n = arg(a, 0);
    if n.is_nil() {
        check_policy(th, "self")?;
        let h = unsafe { dlopen(std::ptr::null(), 2) };
        return Ok(ary_new(vec![int_from_i128(h as usize as i128), Value::NIL]));
    }
    let name = to_s_string(th, n)?;
    check_policy(th, &short_name(&name))?;
    let mut last = String::new();
    for c in lib_candidates(&name) {
        let cs = std::ffi::CString::new(c.clone()).unwrap();
        let h = unsafe { dlopen(cs.as_ptr(), 2 | 0x100) };
        if !h.is_null() {
            return Ok(ary_new(vec![int_from_i128(h as usize as i128), str_from(c)]));
        }
        let e = unsafe { dlerror() };
        if !e.is_null() && last.is_empty() {
            last = unsafe { std::ffi::CStr::from_ptr(e) }.to_string_lossy().into_owned();
        }
    }
    Err(th.raise(st().load_err, format!("Could not open library '{}': {}", name, last)))
}
fn n_dlsym(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let h = to_int(th, arg(a, 0), Int::U64)? as usize;
    let n = to_s_string(th, arg(a, 1))?;
    let cs = std::ffi::CString::new(n).map_err(|_| th.arg_error("symbol name contains null byte"))?;
    let p = unsafe { dlsym(h as *mut _, cs.as_ptr()) };
    Ok(if p.is_null() { Value::NIL } else { int_from_i128(p as usize as i128) })
}
fn n_jit_sym(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let n = to_s_string(th, arg(a, 1))?;
    let j = jit(th)?;
    let id = expect_int(th, arg(a, 0))? as usize;
    if !j.modules.get(id).map(|m| m.contains(&n)).unwrap_or(false) {
        return Ok(Value::NIL);
    }
    Ok(match j.addr(&n) {
        Some(p) => int_from_i128(p as i128),
        None => Value::NIL,
    })
}
fn n_jit_syms(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let j = jit(th)?;
    let id = expect_int(th, arg(a, 0))? as usize;
    let v: Vec<Value> = j.modules.get(id).map(|m| m.iter().map(str_from).collect()).unwrap_or_default();
    Ok(ary_new(v))
}
fn n_load_ir(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_policy(th, "compile")?;
    let path = to_s_string(th, arg(a, 0))?;
    let bytes = std::fs::read(&path).map_err(|e| th.raise(st().load_err, format!("cannot read {}: {}", path, e)))?;
    load_bytes(th, &bytes, &path)
}
pub fn load_bytes(th: &mut Thread, bytes: &[u8], name: &str) -> R {
    let j = jit(th)?;
    match j.load(bytes, name) {
        Ok(id) => Ok(fix(id as i64)),
        Err(e) => Err(th.raise(st().compile_err, format!("{}: {}", name, e))),
    }
}
fn n_errno(_th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    Ok(fix(unsafe { ERRNO } as i64))
}
fn n_set_errno(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let e = to_int(th, arg(a, 0), Int::I32)?;
    unsafe {
        ERRNO = e as i32;
        *__errno_location() = e as i32;
    }
    Ok(arg(a, 0))
}
fn n_malloc(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, arg(a, 0))?;
    if n < 0 {
        return Err(th.arg_error("negative allocation size"));
    }
    Ok(ptr::alloc_ptr(Value::NIL, n as usize, false, false))
}
fn n_alloc(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let n = expect_int(th, arg(a, 0))?;
    if n < 0 {
        return Err(th.arg_error("negative allocation size"));
    }
    Ok(ptr::alloc_ptr(Value::NIL, n as usize, true, true))
}
fn n_free(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    call(th, arg(a, 0), intern("free"), &[])
}
/// `Native.string(str)`: NUL-terminated auto-freed copy.
fn n_string(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let v = arg(a, 0);
    if !is_string(v) {
        return Err(raise_conv(th, v, "String"));
    }
    let b = rstr(v).s.clone();
    let p = ptr::alloc_ptr(Value::NIL, b.len() + 1, true, true);
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), ptr::pd(p).unwrap().addr as *mut u8, b.len()) };
    Ok(p)
}
fn n_sizeof(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let t = parse(th, arg(a, 0))?;
    Ok(fix(t.size() as i64))
}
fn n_policy(th: &mut Thread, _s: Value, _a: &[Value], _b: Value) -> R {
    let p = &st().policy;
    let h = hash_new();
    let m = match p.mode {
        Mode::Allow => "allow",
        Mode::Deny => "deny",
        Mode::List => "list",
    };
    hash_set(th, h, intern("mode"), intern(m))?;
    let l = ary_new(p.list.iter().map(str_from).collect());
    hash_set(th, h, intern("allow"), l)?;
    let g = ary_new(p.log.iter().map(str_from).collect());
    hash_set(th, h, intern("granted"), g)?;
    Ok(h)
}
/// `Native.restrict!(list)` / `Native.restrict!(:deny)`: narrows the policy for
/// the rest of the process (it can never be widened again).
fn n_restrict(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    let v = arg(a, 0);
    let p = &mut st().policy;
    if obj_class(v) == vm().c.symbol && sym_str(v) == "deny" {
        p.mode = Mode::Deny;
        p.list.clear();
        return Ok(Value::NIL);
    }
    if !is_array(v) {
        return Err(th.type_error("restrict! takes an Array of library names or :deny"));
    }
    let mut want = vec![];
    for &x in ary(v).clone().iter() {
        want.push(short_name(&to_s_string(th, x)?));
    }
    let p = &mut st().policy;
    match p.mode {
        Mode::Deny => {}
        Mode::Allow => {
            p.mode = Mode::List;
            p.list = want;
        }
        Mode::List => p.list.retain(|x| want.contains(x)),
    }
    Ok(Value::NIL)
}
fn n_compile_c(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_policy(th, "compile")?;
    let src = to_s_string(th, arg(a, 0))?;
    let mut flags = vec![];
    if is_array(arg(a, 1)) {
        for &f in ary(arg(a, 1)).clone().iter() {
            flags.push(to_s_string(th, f)?);
        }
    }
    let lang = if is_string(arg(a, 2)) { rs(arg(a, 2)) } else { "c".to_string() };
    match clang::compile(&src, &flags, &lang) {
        Ok(bc) => load_bytes(th, &bc, "compile_c"),
        Err(e) => Err(th.raise(st().compile_err, e)),
    }
}
fn n_header(th: &mut Thread, _s: Value, a: &[Value], _b: Value) -> R {
    check_policy(th, "compile")?;
    let h = to_s_string(th, arg(a, 0))?;
    let mut flags = vec![];
    if is_array(arg(a, 1)) {
        for &f in ary(arg(a, 1)).clone().iter() {
            flags.push(to_s_string(th, f)?);
        }
    }
    match clang::header(&h, &flags) {
        Ok(decls) => Ok(clang::to_ruby(&decls)),
        Err(e) => Err(th.raise(st().compile_err, e)),
    }
}

const PRELUDE: &str = include_str!("prelude.rb");
const FIDDLE: &str = include_str!("fiddle.rb");
const FFI: &str = include_str!("ffi.rb");
const HEADER: &str = include_str!("header.rb");

/// `Native.header(...)`: loads the Ruby half on first use, then forwards.
fn n_header_lazy(th: &mut Thread, s: Value, a: &[Value], b: Value) -> R {
    let kw = th.take_kw();
    eval_src(th, HEADER, "<internal:native/header>")?;
    call_kw(th, s, intern("header"), a, b, kw)
}

fn eval_src(th: &mut Thread, src: &str, file: &str) -> R<()> {
    match vm().hooks.eval {
        Some(h) => h(th, src.as_bytes(), file, 1, vm().main_obj, Value::NIL).map(|_| ()),
        None => Err(th.raise(vm().c.load_error, "jdruby-native: no eval hook installed")),
    }
}
static mut FIDDLE_DONE: bool = false;
fn feat_fiddle(th: &mut Thread) -> R<()> {
    ensure_native(th)?;
    if unsafe { FIDDLE_DONE } {
        return Ok(());
    }
    unsafe { FIDDLE_DONE = true };
    eval_src(th, FIDDLE, "<internal:fiddle>")
}
fn feat_ffi(th: &mut Thread) -> R<()> {
    // Reached as "ffi" and as "jdruby/ffi_builtin" (lib/jdruby/gems/gems/ffi-*/lib/ffi.rb,
    // the default ffi gem's file): evaluate the layer once.
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if DONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Ok(());
    }
    ensure_native(th)?;
    eval_src(th, FFI, "<internal:ffi>")
}
fn feat_native(th: &mut Thread) -> R<()> {
    ensure_native(th)
}

/// Registers `Native` (autoloaded on first reference, so programs that do not
/// use it pay nothing) and the `native`/`fiddle`/`ffi` features. Call after the
/// core classes, the eval hook and the JIT are installed.
pub fn init(opts: &Options) {
    unsafe {
        if (*std::ptr::addr_of!(OPTS)).is_some() {
            return;
        }
        *std::ptr::addr_of_mut!(OPTS) = Some(opts.clone());
    }
    let bf = &mut vm().builtin_features;
    bf.insert("native".into(), feat_native);
    bf.insert("fiddle".into(), feat_fiddle);
    bf.insert("fiddle/import".into(), feat_fiddle);
    bf.insert("fiddle/types".into(), feat_fiddle);
    bf.insert("ffi".into(), feat_ffi);
    bf.insert("jdruby/ffi_builtin".into(), feat_ffi);
    cdata(vm().c.object).autoload.insert(intern("Native").0, "native".into());
}
static mut OPTS: Option<Options> = None;

fn ensure_native(th: &mut Thread) -> R<()> {
    unsafe {
        if (*std::ptr::addr_of!(ST)).is_some() {
            return Ok(());
        }
    }
    let opts = unsafe { (*std::ptr::addr_of!(OPTS)).clone().unwrap_or_default() };
    setup(&opts);
    eval_src(th, PRELUDE, "<internal:native>")
}

fn setup(opts: &Options) {
    let env_mode = std::env::var("JDRUBY_NATIVE").unwrap_or_default();
    let env_list = std::env::var("JDRUBY_ALLOW_NATIVE").unwrap_or_default();
    let mode_s = if opts.policy.is_empty() { env_mode } else { opts.policy.clone() };
    let mut list: Vec<String> = opts.allow.iter().flat_map(|s| s.split(',').map(|x| x.trim().to_string())).filter(|s| !s.is_empty()).collect();
    if list.is_empty() {
        list = env_list.split(',').map(|x| x.trim().to_string()).filter(|s| !s.is_empty()).collect();
    }
    let list: Vec<String> = list.iter().map(|x| if x == "self" || x == "compile" || x == "*" { x.clone() } else { short_name(x) }).collect();
    let mode = match mode_s.as_str() {
        "deny" => Mode::Deny,
        _ if !list.is_empty() => Mode::List,
        _ => Mode::Allow,
    };
    let native = define_module("Native");
    let se = vm().c.standard_error;
    let err = define_class_under(native, "Error", se);
    let holder = ary_new(vec![Value::NIL]);
    add_root(holder);
    let s = St {
        native,
        ptr_cls: define_class_under(native, "Pointer", vm().c.object),
        fn_cls: define_class_under(native, "Function", vm().c.object),
        cb_cls: Value::NIL,
        struct_cls: define_class_under(native, "Struct", vm().c.object),
        enum_cls: define_class_under(native, "Enum", vm().c.object),
        err,
        null_err: define_class_under(native, "NullPointerError", err),
        bounds_err: define_class_under(native, "BoundsError", vm().c.index_error),
        free_err: define_class_under(native, "UseAfterFreeError", err),
        policy_err: define_class_under(native, "PolicyError", vm().c.security_error),
        sym_err: define_class_under(native, "SymbolNotFound", vm().c.load_error),
        load_err: define_class_under(native, "LoadError", vm().c.load_error),
        compile_err: define_class_under(native, "CompileError", err),
        layouts: HashMap::new(),
        cb_sigs: vec![],
        cb_cache: HashMap::new(),
        jit: None,
        policy: Policy { mode, list, log: vec![] },
        holder,
        tmp_n: 0,
    };
    unsafe { *std::ptr::addr_of_mut!(ST) = Some(s) };
    let st = st();
    st.cb_cls = define_class_under(native, "Callback", st.ptr_cls);
    ptr::init(st.ptr_cls);
    const_set(st.ptr_cls, intern("NULL"), ptr::new_ptr(st.ptr_cls, 0, None, Value::NIL));
    let f = st.fn_cls;
    def(f, "call", -1, f_call_va);
    for n in ["address", "to_i"] {
        def(f, n, 0, f_addr);
    }
    def(f, "arity", 0, f_arity);
    def(f, "inspect", 0, f_inspect);
    def(f, "name", 0, f_name);
    for (n, a, fun) in [
        ("__fn", 5, n_fn as RFn),
        ("__attach", 4, n_attach),
        ("__callback", -3, n_callback),
        ("__dlopen", 1, n_dlopen),
        ("__dlsym", 2, n_dlsym),
        ("__jit_sym", 2, n_jit_sym),
        ("__jit_syms", 1, n_jit_syms),
        ("__load_ir", 1, n_load_ir),
        ("__compile_c", 3, n_compile_c),
        ("__header", 2, n_header),
        ("errno", 0, n_errno),
        ("errno=", 1, n_set_errno),
        ("malloc", 1, n_malloc),
        ("alloc", 1, n_alloc),
        ("free", 1, n_free),
        ("string", 1, n_string),
        ("sizeof", 1, n_sizeof),
        ("policy", 0, n_policy),
        ("restrict!", 1, n_restrict),
        ("header", -1, n_header_lazy),
    ] {
        def_s(native, n, a, fun);
    }
}
